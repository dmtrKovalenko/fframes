"""Exercise real Rust projects through the public browser SDK. Run with just e2e-web."""

import json
import os
from pathlib import Path
from subprocess import check_output, run
from tempfile import TemporaryDirectory
import tomllib
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

editor = Path(__file__).resolve().parents[1]
root = editor.parent
# Keep the complete timelines and full image sizes, sampling fewer frames in CI.
fps = 4
# Project, reference PNG and time in seconds, expected duration in seconds.
projects = {
    "hello-world": ({"5s": 5, "20s": 20}, 30),
    "shaders": ({"2s": 2, "6s": 6}, 8),
    "neon-triangle": ({"2s": 2, "4s": 4}, 6),
    "ripple": ({"192": 4}, 12),
    "svg-in-3d": ({None: 1}, 8),
    "tiktok": ({"10s": 10, "30s": 30}, 3070 / 60),
}


def build(site):
    target = Path(os.getenv("CARGO_TARGET_DIR", root / "target")).resolve()
    for name in (*projects, "beta"):
        manifest = root / "examples" / name / "editor/editor-bridge/Cargo.toml"
        crate = tomllib.loads(manifest.read_text())
        lib = crate["lib"].get("name", crate["package"]["name"].replace("-", "_"))
        run(
            [
                "cargo",
                "build",
                "--manifest-path",
                manifest,
                "--lib",
                "--release",
                "--target",
                "wasm32-unknown-unknown",
                "--target-dir",
                target,
            ],
            cwd=root,
            check=True,
        )
        run(
            [
                os.getenv("WASM_BINDGEN", "wasm-bindgen"),
                "--target",
                "web",
                "--out-name",
                "index",
                "--out-dir",
                site / name,
                target / "wasm32-unknown-unknown/release" / (lib + ".wasm"),
            ],
            check=True,
        )
    run(
        [
            "node_modules/.bin/esbuild",
            "tests/projects.js",
            "--bundle",
            "--format=esm",
            "--external:fs",
            "--external:path",
            "--external:module",
            '--define:process.env.NODE_ENV="production"',
            f"--outfile={site}/app.js",
        ],
        cwd=editor,
        check=True,
    )
    (site / "index.html").write_text(
        '<link rel="stylesheet" href="/app.css"><div id="root"></div>'
        '<script type="module" src="/app.js"></script>'
    )


def pixels(path, seconds=0, *, aspect=None):
    filters = "scale=320:180:flags=area"
    if aspect:
        # The player centers portrait videos inside the preview area.
        filters = f"crop='min(iw,ih*{aspect})':'min(ih,iw/{aspect})'," + filters
    return check_output(
        [
            "ffmpeg",
            "-v",
            "error",
            "-ss",
            str(seconds),
            "-i",
            path,
            "-frames:v",
            "1",
            "-vf",
            filters,
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ]
    )


def compare(reference, actual):
    assert len(reference) == len(actual) == 320 * 180 * 3
    error = sum(abs(x - y) for x, y in zip(reference, actual)) / len(actual)
    # Different font rasterizers, preview resolution and lossy VP9 compression.
    assert error < 8, f"Mean absolute RGB difference from native is {error:.2f}/255"
    return round(error, 2)


def verify(path, meta, duration):
    info = json.loads(
        check_output(
            [
                "ffprobe",
                "-v",
                "error",
                "-count_frames",
                "-show_streams",
                "-of",
                "json",
                path,
            ]
        )
    )
    video, *audio = info["streams"]
    assert video["codec_name"] == "vp9"
    assert int(video["nb_read_frames"]) == meta["durationInFrames"]
    assert abs(meta["durationInFrames"] - fps * duration) < 1
    assert (video["width"], video["height"]) == (meta["width"], meta["height"])
    assert bool(audio) == meta["hasAudio"]
    if audio:
        assert audio[0]["codec_name"] == "opus"
        samples = check_output(
            [
                "ffmpeg",
                "-v",
                "error",
                "-i",
                path,
                "-map",
                "0:a",
                "-ac",
                "1",
                "-ar",
                "8000",
                "-f",
                "s16le",
                "-",
            ]
        )
        assert any(samples), "Unexpected silence"


def check(page, site, name, frames, duration):
    meta = page.evaluate("args => openProject(...args)", [name, fps])
    assert meta["hasAudio"] == (name in ("ripple", "tiktok"))
    page.get_by_role("button", name="Play", exact=True).click()
    page.wait_for_function(
        "Number(document.querySelector('.ff-scrub').ariaValueNow) > 0"
    )
    page.get_by_role("button", name="Pause", exact=True).click()
    preview = page.locator("#editor-preview > svg")
    if name == "shaders":
        page.evaluate("checkUniforms()")
        page.evaluate("edit({title: 'Ada & Ben <3', tint: '#007fff', speed: 1.5})")
        preview.get_by_text("Ada & Ben <3").wait_for()
        page.evaluate("resetProject()")
        preview.get_by_text("GPU shaders").wait_for()
    key, second = next(iter(frames.items()))
    page.evaluate("seek", second * fps)
    page.wait_for_function(
        "n => Number(document.querySelector('.ff-scrub').ariaValueNow) === n",
        arg=second * fps,
    )
    native = root / "e2e/snapshots" / name
    preview.screenshot(path=site / "preview.png")
    aspect = meta["width"] / meta["height"]
    still = pixels(site / "preview.png", aspect=aspect)
    if name == "svg-in-3d":
        # A missing nested <image> removes the blue cube from both paths.
        # Comparing the preview to its export alone would pass a blank screen.
        assert (
            sum(
                b > 155 and b - r > 100 and b - g > 45
                for r, g, b in zip(still[::3], still[1::3], still[2::3])
            )
            > 150
        ), "Missing cube on the monitor"
    if key is not None:
        compare(pixels(native / f"{key}.png"), still)
    with page.expect_download(timeout=180000) as download:
        page.evaluate("renderProject()")
    path = site / f"{name}.webm"
    download.value.save_as(path)
    verify(path, meta, duration)
    exported = [
        compare(pixels(native / f"{key}.png") if key else still, pixels(path, second))
        for key, second in frames.items()
    ]
    print(f"{name} passed, mean RGB error in WebM {exported}")


def test(site):
    build(site)
    files = {"/" + str(f.relative_to(site)): f for f in site.rglob("*") if f.is_file()}
    beta = {
        f.name: "/media/" + f.name
        for f in (root / "examples/beta/media").iterdir()
        if f.is_file()
    }
    files.update(
        {url: root / "examples/beta/media" / name for name, url in beta.items()}
    )
    files["/canvaskit.wasm"] = editor / "node_modules/canvaskit-wasm/bin/canvaskit.wasm"
    with sync_playwright() as p:
        browser = p.chromium.launch(
            executable_path=os.getenv("CHROMIUM_PATH"),
            args=["--enable-unsafe-swiftshader", "--mute-audio"],
        )
        page = browser.new_page()
        errors = []
        page.on("pageerror", lambda error: errors.append(error.stack))
        page.route(
            "http://localhost/**",
            lambda route: route.fulfill(path=files[urlsplit(route.request.url).path]),
        )
        page.goto("http://localhost/index.html")
        page.evaluate("checkMissingBackend()")
        # The Marketing scene brings its own static assets into Beta.
        page.evaluate("media => openProject('beta', 60, media)", beta)
        page.evaluate("seek(1500)")
        image = page.locator('#editor-preview image[href^="blob:"]').first
        url = image.get_attribute("href", timeout=5000)
        page.evaluate("seek(1501)")
        page.wait_for_function(
            "document.querySelector('.ff-scrub').ariaValueNow === '1501'"
        )
        assert image.get_attribute("href") == url
        page.evaluate("closeProject()")
        for name, (frames, duration) in projects.items():
            check(page, site, name, frames, duration)
            assert not errors, errors
        browser.close()


if __name__ == "__main__":
    with TemporaryDirectory() as folder:
        test(Path(folder))
