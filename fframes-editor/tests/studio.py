"""Run after the editor build with Python Playwright and Chromium installed (or set CHROMIUM_PATH)."""

import os
import re
from pathlib import Path
from subprocess import check_output

from playwright.sync_api import sync_playwright

root = Path(__file__).resolve().parents[1]
bundle = check_output(
    [
        "node_modules/.bin/esbuild",
        "tests/studio.jsx",
        "--bundle",
        "--format=esm",
        "--external:mediabunny",
        '--define:process.env.NODE_ENV="production"',
    ],
    cwd=root,
)
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(
        executable_path=os.getenv("CHROMIUM_PATH"),
        args=["--autoplay-policy=document-user-activation-required"],
    )
    page = browser.new_page()
    page.set_default_timeout(5000)
    errors = []
    page.on("pageerror", lambda error: errors.append(error.stack))
    page.on(
        "console",
        lambda message: (
            errors.append(message.text) if message.type == "error" else None
        ),
    )
    page.add_init_script("""
        window.clocks = [];
        window.AudioContext = class extends AudioContext {
            constructor(...args) {super(...args); clocks.push(this)}
            createBufferSource() {
                const node = super.createBufferSource();
                const start = node.start.bind(node);
                (this.nodes ??= new Set()).add(node);
                const disconnect = node.disconnect.bind(node);
                node.disconnect = () => {this.nodes.delete(node); disconnect()};
                node.start = (when, offset, duration) => {
                    this.offset = offset;
                    start(when, offset, duration);
                };
                return node;
            }
            createGain() {
                const gain = super.createGain();
                this.analyser = this.createAnalyser();
                gain.connect(this.analyser);
                return gain;
            }
        };
    """)
    page.route(
        "http://localhost/",
        lambda route: route.fulfill(
            content_type="text/html",
            body=(
                '<script type="importmap">{"imports":{"mediabunny":"/mediabunny.js"}}</script>'
                '<form id="root"></form><h1 class="hidden">Host</h1>'
            ),
        ),
    )
    page.route(
        "http://localhost/audio.mp3",
        lambda route: route.fulfill(
            path=root.parent / "examples/audio-announce/dynamic_media/audio.mp3"
        ),
    )
    page.route(
        "http://localhost/font.ttf",
        lambda route: route.fulfill(
            path=root.parent / "examples/hello-world/media/DMSans-Medium.ttf"
        ),
    )
    page.route(
        "http://localhost/other.ttf",
        lambda route: route.fulfill(
            path=root.parent / "examples/hello-world/media/JetBrainsMono-Regular.ttf"
        ),
    )
    pending_images = []
    page.route("http://localhost/pending.png", lambda route: pending_images.append(route))
    page.route(
        "http://localhost/mediabunny.js",
        lambda route: route.fulfill(
            path=root / "node_modules/mediabunny/dist/bundles/mediabunny.mjs",
            content_type="text/javascript",
        ),
    )
    page.route(
        re.compile(r"http://localhost/(renderer|fframes-runtime)\.js$"),
        lambda route: route.fulfill(
            path=root / "dist" / Path(route.request.url).name,
            content_type="text/javascript",
        ),
    )
    page.goto("http://localhost/")
    heading = page.get_by_role("heading", name="Host")
    host_font = heading.evaluate("node => getComputedStyle(node).fontSize")
    page.add_style_tag(path=root / "dist/fframes-editor.css")
    # Tailwind 3 fails to build an application that imports these names.
    css = (root / "dist/fframes-editor.css").read_text()
    assert not re.search(r"@layer [^{;]*\b(?<!-)(base|components|utilities)\b", css)
    assert heading.evaluate("node => getComputedStyle(node).fontSize") == host_font
    assert heading.is_visible()
    page.add_script_tag(content=bundle.decode(), type="module")
    page.wait_for_function("window.testReady !== undefined")
    page.evaluate("testReady")
    # A multiline transform still gets the project's fallback viewBox.
    assert page.locator("#editor-preview svg").get_attribute("viewBox") == "0 0 640 360"
    page.wait_for_function(
        "async () => !editor.buffering && await pixelAtSource(200, 0) >= 0 && await pixelAtSource(280, 0) > 220"
    )
    # The playhead is still on the black frame. Later thumbnails must show green.
    page.wait_for_function("""() => {
        const film = document.querySelector(".ff-film");
        const pixels = film.getContext("2d").getImageData(0, film.height * 0.64, film.width, 1).data;
        for (let x = Math.floor(film.width * 2 / 3); x < film.width; x++)
            if (pixels[4 * x + 1] > 200) return true;
        return false;
    }""")
    assert 0 <= page.evaluate("pixelAtSource(200, 0)") < 20
    assert page.locator("#root button:not([type=button])").count() == 0
    page.get_by_role("button", name="Play", exact=True).click()
    page.wait_for_function(
        "clocks.length === 1 && clocks[0].state === 'running' && clocks[0].currentTime > 0.18"
    )
    page.wait_for_function("""() => {
        const samples = new Float32Array(1024);
        clocks[0].analyser.getFloatTimeDomainData(samples);
        return samples.some(value => Math.abs(value) > 0.01);
    }""")
    page.evaluate("clocks[0].suspend()")
    page.wait_for_function(
        "clocks[0].currentTime + 0.1 < Number(document.querySelector('.ff-scrub').ariaValueNow) / 12"
    )
    page.evaluate("clocks[0].resume()")
    page.wait_for_function("clocks[0].offset > 0.25", timeout=2000)
    page.get_by_role("button", name="Pause", exact=True).click()
    assert page.evaluate("clocks[0].onstatechange === null")
    assert "Frame 0" not in page.locator("#editor-preview").inner_text()
    page.evaluate("editor.seek(0)")
    page.wait_for_function(
        "async () => await pixelAtSource() >= 0 && await pixelAtSource() < 20"
    )
    page.get_by_text("Outro", exact=True).click()
    page.wait_for_function("async () => await pixelAtSource() > 220")
    assert page.locator(".ff-scenes button").count() == 2
    page.keyboard.press("[")
    assert "Frame 0" in page.locator("#editor-preview").inner_text()
    page.keyboard.press("]")
    assert "Frame 6" in page.locator("#editor-preview").inner_text()
    page.get_by_text("Blue", exact=True).click()
    assert page.locator("#editor-preview rect").get_attribute("fill") == "blue"
    assert "Frame 6" in page.locator("#editor-preview").inner_text()
    page.locator(".ff-studio").focus()
    page.keyboard.press("=")
    page.locator(".ff-tracks").hover()
    page.locator(".ff-hover").wait_for()
    page.mouse.wheel(120, 0)
    page.locator(".ff-hover").wait_for(state="detached")
    page.keyboard.press("=")
    page.keyboard.press("t")
    page.locator(".ff-timeline").wait_for(state="detached")
    page.keyboard.press("t")
    page.locator(".ff-playhead").wait_for()
    page.keyboard.press("-")
    page.keyboard.press("-")
    page.evaluate("testPlayers()")
    host_css = page.add_style_tag(content="svg { max-width: 20px }")
    assert page.evaluate(
        "other.shadow.querySelector('.ff-preview svg').getBoundingClientRect().width > 100"
    )
    host_css.evaluate("node => node.remove()")
    page.locator("main .ff-transport [aria-label=Play]").hover()
    page.wait_for_function("""() => {
        const tip = other.shadow.querySelector('.ff-mount .ff-tooltip')?.getBoundingClientRect();
        return tip && tip.top >= 0 && tip.bottom <= innerHeight;
    }""")
    page.evaluate("other.shadow.querySelector('.ff-studio').focus()")
    page.keyboard.press("Space")
    page.wait_for_function("other.events.includes('Broken frame')")
    assert page.evaluate("other.events") == ["play", "pause", "Broken frame"]
    assert page.evaluate("clocks[1].onstatechange === null")
    page.evaluate("other.recover()")
    page.wait_for_function("other.events.includes('ended')")
    assert page.evaluate("other.events.slice(3, 6)") == ["Edited", 4, "play"]
    assert page.evaluate("other.events.slice(-3)") == [11, "pause", "ended"]
    assert page.evaluate("other.mixers") == 1
    assert "Frame 6" in page.locator("#editor-preview").inner_text()
    page.evaluate("other.player.dispose()")
    page.wait_for_function("other.released === 1 && clocks[1].state === 'closed'")
    page.evaluate("other.shadow.host.remove()")
    page.evaluate("testStaticAudio()")
    page.evaluate("testMix()")
    page.evaluate("mix.player.play()")
    page.wait_for_function("mix.peak > 0.4")
    page.evaluate("mix.player.update({gain: 0.05})")
    page.wait_for_function("mix.peak > 0.04 && mix.peak < 0.06")
    page.evaluate("mix.player.update({title: 'Same mix'})")
    page.wait_for_function("mix.host.innerText.includes('Same mix')")
    assert page.evaluate("mix.mixers") == 2
    page.evaluate("mix.player.update({gain: -1})")
    page.wait_for_function("mix.host.innerText.includes('The video panicked')")
    message = page.evaluate("mix.player.render().catch(error => error.message)")
    assert message.startswith("The video panicked")
    page.evaluate("mix.player.update({gain: 0.5, title: 'Fixed'})")
    page.wait_for_function("mix.host.innerText.includes('Fixed') && mix.peak > 0.4")
    page.evaluate("mix.player.update({title: 'Constant', gain: 0.4})")
    page.evaluate("mix.player.setPlaybackRate(0.9)")
    page.wait_for_function("mix.peak > 0.35 && mix.peak < 0.45")
    assert page.evaluate("mix.loudest(2.5)") < 0.41, "Audio blocks overlap"
    # Some Chromium builds dispatch "ended" twice at high speed.
    assert page.evaluate("""() => {
        const { nodes } = clocks.at(-1);
        const [node] = nodes;
        for (let i = 0; i < 3; i++) node.dispatchEvent(new Event("ended"));
        return nodes.size;
    }""") <= 3, "A repeated ended event queued more audio"
    page.evaluate("clocks.at(-1).suspend()")
    page.wait_for_function("clocks.at(-1).state === 'suspended'")
    page.evaluate("mix.player.setVolume(100)")
    page.wait_for_function("clocks.at(-1).state === 'running'")
    size = page.get_by_role("spinbutton", name="size")
    for keys, value in (("-0.5", -0.5), ("1e1", 10), ("700", 700)):
        size.press("ControlOrMeta+a")
        size.press("Backspace")
        size.press_sequentially(keys)
        assert page.evaluate("mix.player.getValues().size") == value
    size.fill("")
    page.evaluate("mix.player.update({size: 800})")
    size.blur()
    assert size.input_value() == "800"
    assert page.evaluate("mix.player.getValues().size") == 800
    size.fill("")
    size.blur()
    assert page.evaluate("mix.player.getValues().size") == 500
    assert size.input_value() == "500"
    page.evaluate("mix.player.pause()")
    page.wait_for_function("mix.peak === 0")
    page.wait_for_timeout(300)
    assert page.evaluate("mix.peak") == 0, "Paused audio kept playing"
    assert page.evaluate("clocks.at(-1).nodes.size") == 0
    page.evaluate("mix.player.setVolume(37); mix.player.setMuted(true)")
    page.evaluate("mix.player.update({title: 'Silent'})")
    page.wait_for_function("!mix.host.querySelector('.ff-volume')")
    page.evaluate("mix.player.update({title: 'Audible'})")
    page.wait_for_function("mix.host.querySelector('[aria-label=Unmute]')")
    page.evaluate("mix.player.setMuted(false)")
    page.wait_for_function("mix.host.querySelector('.ff-volume [role=slider]').ariaValueNow === '37'")
    page.evaluate("mix.player.dispose(); mix.host.remove()")
    page.evaluate("testShaderHold()")
    assert pending_images
    for route in pending_images:
        route.fulfill(content_type="image/svg+xml", body='<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"/>')
    page.wait_for_function("shader.layer() && !shader.player.buffering")
    page.evaluate("shader.player.dispose(); shader.host.remove()")
    page.evaluate("testParallelLoad()")
    page.evaluate("testPlaybackEdits()")
    page.evaluate("testFontFamily()")
    page.evaluate("testBrokenMarkup()")
    # React logs the error it hands to the player.
    assert [e.split(":")[0] for e in errors] == ["InvalidCharacterError"], errors
    errors.clear()
    page.evaluate("testCanvasText()")
    print(page.evaluate("testCanvasFrames()"))
    page.evaluate("testDecoderCancel()")
    assert page.evaluate("testCancel()") == "AbortError"
    codec, audio, count, last = page.evaluate("testRender('webm')")
    assert (codec, audio, count) == ("vp9", "opus", 12)
    assert abs(last - 11 / 12) < 0.002
    assert page.evaluate("testRender('webm', 'svg')") == [codec, audio, count, last]
    if page.evaluate(
        "VideoEncoder.isConfigSupported({codec:'avc1.42001f',width:640,height:360,bitrate:1000000,framerate:12}).then(r=>r.supported)"
    ) and page.evaluate(
        "AudioEncoder.isConfigSupported({codec:'mp4a.40.2',numberOfChannels:2,sampleRate:48000,bitrate:192000}).then(r=>r.supported)"
    ):
        assert page.evaluate("testRender('mp4')")[:3] == ["avc", "aac", 12]
        print("MP4 verified")
    page.evaluate("editor.play()")
    page.wait_for_function(
        "document.querySelector('#editor-preview').innerText !== 'Frame 6'"
    )
    page.evaluate("editor.dispose()")
    page.wait_for_function("clocks[0].state === 'closed'")
    assert page.locator("#fframes-editor").count() == 0
    page.evaluate("""() => {
        Object.defineProperty(window, 'localStorage', {
            get() {throw new DOMException('Storage disabled', 'SecurityError')}
        });
        window.AudioContext = class {
            constructor() {throw new DOMException('Audio disabled', 'NotAllowedError')}
        };
    }""")
    page.evaluate("() => {window.late = disposeWhileLoading(); return testEmbed()}")
    assert page.evaluate("late") == "AbortError"
    page.wait_for_function("document.querySelector('.ff-scrub').ariaValueNow === '15'")
    assert page.locator(".ff-workspace").get_attribute("data-vertical") == "true"
    assert page.locator(".ff-lane").count() == 2
    assert page.locator(".ff-scenes").count() == 0
    assert page.locator(".ff-project-logo").inner_text() == "Custom mark"
    assert page.locator(".ff-counter img").count() == 0
    assert page.locator(".ff-strip").bounding_box()["width"] > 180
    page.locator(".ff-studio").focus()
    page.keyboard.press("]")
    assert page.locator(".ff-scrub").get_attribute("aria-valuenow") == "15"
    page.wait_for_function("""() => {
        const film = document.querySelector(".ff-film");
        return film.getContext("2d").getImageData(2,10,1,1).data[0] > 220;
    }""")
    page.evaluate("embedded.update({blank: true})")
    page.wait_for_function("""() => {
        const film = document.querySelector(".ff-film");
        return film.getContext("2d").getImageData(2,10,1,1).data[3] === 0;
    }""")
    page.evaluate("embedded.reset()")
    assert page.locator(".ff-studio").get_attribute("data-theme") == "dark"
    assert page.locator("html").get_attribute("data-theme") == "light"
    page.get_by_role("button", name="Play", exact=True).click()
    page.wait_for_function(
        "Number(document.querySelector('.ff-scrub').ariaValueNow) > 16"
    )
    page.get_by_role("button", name="Pause", exact=True).click()
    assert page.evaluate("testStream(true)") == "aborted"
    assert page.evaluate("testStream('pending')") == "aborted"
    assert page.evaluate("testStream('frame')") == "failed"
    assert page.evaluate("testStream('failure')") == "failed"
    assert page.evaluate("testStream(false)") == 30
    page.evaluate("embedded.dispose()")
    print("Embedded portrait editor, gradient fallback and streaming render verified")
    page.evaluate("testModules()")
    page.evaluate("testRenderer()")
    page.evaluate("testParameters()")
    align = page.get_by_role("combobox", name="align")
    assert align.input_value() == "RIGHT"
    page.get_by_role("textbox", name="id", exact=True).fill("9007199254740992")
    page.wait_for_function("savedInputs.id === '9007199254740992'")
    page.evaluate("() => { parameterPlayer.update({title: 'Fast'}); parameterPlayer.update({frames: 0}) }")
    page.get_by_role("alert").filter(has_text="Invalid frame count").wait_for()
    draft = page.evaluate("parameterPlayer.getValues()")
    assert draft["color"] == "#0000ff" and draft["frames"] == 0, draft
    assert "align" not in draft and align.input_value() == ""
    page.evaluate("parameterPlayer.update({frames: -1})")
    assert page.evaluate("!('align' in parameterPlayer.getValues())")
    assert page.evaluate("!('color' in savedInputs)")
    page.evaluate("parameterPlayer.update({color: '#ff0000', frames: 12})")
    page.wait_for_function("document.querySelector('#editor-preview rect').getAttribute('fill') === '#ff0000'")
    assert align.input_value() == ""
    align.select_option("left")
    assert page.evaluate("parameterPlayer.getValues().align") == "left"
    align.select_option("")
    page.wait_for_function("!('align' in parameterPlayer.getValues()) && !('align' in savedInputs)")
    frames = page.get_by_role("spinbutton", name="frames")
    frames.fill("1.5")
    page.get_by_role("alert").filter(has_text="Invalid frame count").wait_for()
    frames.fill("1e20")
    page.get_by_role("alert").filter(has_text="large integer").wait_for()
    frames.fill("5")
    page.wait_for_function("savedInputs.frames === 5")
    assert page.evaluate("parameterPlayer.getValues().frames") == 5
    page.wait_for_function("document.querySelector('.ff-scrub').ariaValueNow === '4'")
    page.wait_for_function("savedInputs.title === 'Clamped'")
    assert page.locator(".ff-scenes").count() == 0
    assert page.locator(".ff-counter").inner_text().strip().endswith("/ 4")
    text = page.get_by_role("textbox", name="title")
    text.fill("New title")
    page.wait_for_function(
        "document.querySelector('#editor-preview text').textContent === 'New title'"
    )
    assert text.evaluate("input => input === document.activeElement")
    greeting = page.get_by_role("textbox", name="greeting")
    greeting.fill("Hi")
    greeting.fill("")
    dark = page.get_by_role("checkbox", name="dark")
    dark.check()
    dark.uncheck()
    page.get_by_label("accent", exact=True).fill("#00ff00")
    page.get_by_role("slider", name="size", exact=True).fill("3")
    values = page.evaluate("parameterPlayer.getValues()")
    assert values["greeting"] == "" and values["dark"] is False
    assert values["accent"] == "#00ff00" and values["size"] == 3
    for name in ("greeting", "dark", "accent", "size"):
        page.get_by_role("button", name="Unset " + name).click()
        del values[name]
        assert page.evaluate("parameterPlayer.getValues()") == values
    page.wait_for_function("savedInputs.title === 'New title' && !('size' in savedInputs) && !('greeting' in savedInputs)")
    page.evaluate("() => { parameterPlayer.update({frames: 4}); parameterPlayer.update({frames: 0}) }")
    page.get_by_role("alert").filter(has_text="Invalid frame count").wait_for()
    assert page.evaluate("savedInputs.frames") == 4
    assert page.locator("#editor-preview text").text_content() == "New title"
    reset = page.get_by_role("button", name="Reset changes")
    assert reset.locator("svg").is_visible()
    assert page.get_by_role("button", name="Close project").locator("svg").is_visible()
    reset.click()
    page.wait_for_function(
        "document.querySelector('#editor-preview text').textContent === 'Default'"
    )
    assert page.locator(".ff-scenes").count() == 1
    assert page.get_by_role("alert").count() == 0
    assert align.input_value() == "RIGHT"
    page.evaluate("parameterProject.dispose()")
    page.evaluate("testWaveform()")
    page.evaluate("testEarlyAbort()")
    print(
        "Concurrent inputs, renderer reuse, reset and independent player disposal verified"
    )
    assert not errors, errors
    print(
        "WebM, playback, seek, media, live controls, cancellation and teardown verified"
    )
    browser.close()
