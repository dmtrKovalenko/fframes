"""Exercise real Rust projects through the public browser SDK. Run with just e2e-web.

Pass project names to check only those: python tests/projects.py hello-world shaders
"""

from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
from subprocess import check_output, run
import sys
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
    names = (*projects, "beta")
    crates = [
        tomllib.loads(
            (root / "examples" / name / "editor/editor-bridge/Cargo.toml").read_text()
        )
        for name in names
    ]
    # One invocation compiles the shared dependencies and the bridges in parallel.
    run(
        ["cargo", "build", "--lib", "--release", "--target", "wasm32-unknown-unknown"]
        + [arg for crate in crates for arg in ("-p", crate["package"]["name"])],
        cwd=root,
        env={**os.environ, "CARGO_TARGET_DIR": str(target)},
        check=True,
    )

    def bind(name, crate):
        lib = crate["lib"].get("name", crate["package"]["name"].replace("-", "_"))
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

    with ThreadPoolExecutor(4) as pool:
        list(pool.map(bind, names, crates))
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


def compare_exact(reference, actual):
    """Reject one wrong letter or a few pixels of layout. The mean alone passes a different heading."""
    compare(reference, actual)

    def cells(image):
        # Averages of 24 px squares hide edges, chroma subsampling and subpixel offsets.
        return [
            sum(
                image[3 * (320 * (y + dy) + x + dx) + channel]
                for dy in range(4)
                for dx in range(4)
            )
            / 16
            for y in range(0, 180, 4)
            for x in range(0, 320, 4)
            for channel in range(3)
        ]

    wrong = sum(abs(x - y) > 24 for x, y in zip(cells(reference), cells(actual)))
    assert wrong < 4, f"{wrong} areas differ from the native frame"


def check_host(page, site):
    """Edit parameters through <Player> and expect the native frames of the same inputs."""
    edited = json.loads((root / "e2e/params/hello-world.json").read_text())
    native = root / "e2e/snapshots/hello-world-edited"
    page.set_default_timeout(10000)
    page.evaluate("mountHost", fps)
    picture = page.locator(".host .ff-preview > svg")
    picture.get_by_text("Hello Renderer!").wait_for()
    assert page.locator(".host").get_by_text("Loading").count() == 0

    # Typing stays intact while every accepted edit returns through the host's state.
    field = page.locator(".host .ff-project").get_by_role("textbox").first
    field.fill("")
    field.press_sequentially("Typed quickly")
    page.wait_for_function("host.inputs.slug === 'Typed quickly'")
    assert field.input_value() == "Typed quickly"
    accent = "getComputedStyle(document.querySelector('.host .ff-studio')).getPropertyValue('--ff-orange')"
    assert page.evaluate(accent) == "rgb(1, 2, 3)"

    page.evaluate("host.delay = 150")
    field.fill("")
    field.press_sequentially("Saved much later", delay=25)
    page.wait_for_function("host.inputs.slug === 'Saved much later'")
    reports = page.evaluate("host.reports")
    page.wait_for_timeout(400)
    assert page.evaluate("host.reports") == reports, "Echoes of edits loop"
    assert field.input_value() == "Saved much later"
    page.evaluate("host.delay = 0")
    page.mouse.move(0, 0)
    page.wait_for_function("""() => {
        const buttons = [...document.querySelectorAll(".host :is(.ff-play, .ff-render-button)")];
        return buttons.length === 2 && buttons.every(
            node => getComputedStyle(node).backgroundColor === "rgb(1, 2, 3)");
    }""")

    # The host can take back a rejected value, also one that failed the first load.
    page.evaluate("host.setInputs({ slug: 'Valid', size: 100 })")
    picture.get_by_text("Hello Valid").wait_for()
    alert = page.locator(".host [role=alert]")
    page.evaluate("host.setInputs({ slug: 'Valid', size: 5 })")
    alert.wait_for()
    page.evaluate("host.setInputs({ slug: 'Valid', size: 100 })")
    alert.wait_for(state="detached")
    page.evaluate("host.setInputs({ size: 5 }); host.setUi('other')")
    page.locator(".host .ff-mount > [role=alert]").wait_for()
    page.evaluate("host.setInputs({ slug: 'Recovered' })")
    picture.get_by_text("Hello Recovered").wait_for()
    errors = page.evaluate("host.errors.splice(0)")
    assert errors and all("size" in error for error in errors), errors
    page.evaluate("host.setUi('studio')")
    picture.get_by_text("Hello Recovered").wait_for()

    # An omitted field returns to its Rust default.
    page.evaluate("host.setInputs({ size: 100 })")
    picture.get_by_text("Hello Renderer!").wait_for()
    assert page.evaluate("host.handle.current.getValues().size") == 100

    def check_still():
        page.wait_for_function("host.handle.current")
        page.evaluate("host.handle.current.ready")
        page.evaluate("host.handle.current.seek", 5 * fps)
        page.wait_for_function(
            "document.querySelector('.host #square')?.getAttribute('x') === '1013'"
        )
        picture.get_by_text("<Ben>").wait_for()
        picture.screenshot(path=site / "host.png")
        still = pixels(site / "host.png", aspect=16 / 9)
        compare_exact(pixels(native / "5s.png"), still)

    page.evaluate("inputs => host.setInputs(inputs)", edited)
    check_still()
    page.evaluate("host.setUi('none')")
    page.locator(".host button").first.wait_for(state="detached")
    check_still()
    with page.expect_download(timeout=180000) as download:
        page.evaluate("host.save()")
    path = site / "edited.webm"
    download.value.save_as(path)
    for key, second in {"5s": 5, "20s": 20}.items():
        compare_exact(pixels(native / f"{key}.png"), pixels(path, second))
    assert page.evaluate("host.errors") == []
    page.evaluate("host.close()")
    page.set_default_timeout(30000)
    print("hello-world with edited inputs passed in a React host")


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


def test(site, selected):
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
            # Headless Chromium has WebGL 2 on macOS only through Metal.
            args=["--mute-audio"]
            + (
                ["--use-angle=metal"]
                if sys.platform == "darwin"
                else ["--enable-unsafe-swiftshader"]
            ),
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
        for name in selected:
            frames, duration = projects[name]
            check(page, site, name, frames, duration)
            if name == "hello-world":
                check_host(page, site)
            assert not errors, errors
        browser.close()


if __name__ == "__main__":
    with TemporaryDirectory() as folder:
        test(Path(folder), sys.argv[1:] or list(projects))
