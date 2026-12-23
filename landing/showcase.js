import { attachFilm } from "./stream.js";
import { defaultFilm } from "./film-goals.js";

const $ = selector => document.querySelector(selector);
const dialog = $("dialog");
const feature = $("#feature");
const mobile = matchMedia("(pointer: coarse) and (max-width: 900px)");
const canHover = matchMedia("(hover: hover)");
const stamp = seconds =>
  new Date(Math.floor(seconds) * 1000).toISOString().slice(14, 19);
let inline;

// Gallery films load after a play request.
let playback;
function playMovie(video, link, start, onError) {
  playback?.abort();
  playback = attachFilm(video, {
    file: link.href,
    stream: link.dataset.stream,
    from: "showcase",
    test,
    start,
    onAttach(playing) {
      // Leave the controls available when the browser requires another tap.
      if (!playing || document.hidden) return;
      const bounds = video.parentElement.getBoundingClientRect();
      if (bounds.top < innerHeight && bounds.bottom > 0)
        video.play().catch(() => {});
    },
    onError,
  });
}

// Native loop skips the ended event. Let the first pass count, then replay
// a seamless cut only while its player remains on screen.
function replayLoop(video, link) {
  if (!link.hasAttribute("data-loop") || document.hidden || !video.ended)
    return false;
  const bounds = video.getBoundingClientRect();
  if (bounds.top >= innerHeight || bounds.bottom <= 0) return false;
  video.currentTime = 0;
  video.play().catch(() => {});
  return true;
}

function openMobile(link, start) {
  $("#title").textContent = titleOf(selected);
  $("#download").href = link.href;
  $("#feature-error").hidden = true;
  $("#film-links").replaceChildren(
    selected.querySelector(".film-info a").cloneNode(true)
  );
  dialog.showModal();
  $("#close animateTransform").beginElement?.();
  feature.poster = link.querySelector("img").src;
  feature.onended = () => {
    if (dialog.open) replayLoop(feature, link);
  };
  playMovie(feature, link, start, () => {
    $("#feature-error").hidden = false;
  });
}

// Six source times and the row of the contact sheet. Ripple has its own
// square thumbnails because the film is portrait.
const strips = [
  ["arm.mp4", [3.9, 9, 12, 17.6, 25, 31], 0],
  ["shader-mode.mp4", [2, 5, 10.5, 13, 19, 23.5], 1],
  ["after-the-rain.mp4", [0, 12, 26.25, 34, 45.75, 55.5], 2],
  ["fframes-demo.mp4", [4, 24, 38, 54, 70, 114], 3],
  ["ripple.mp4", [0, 2.5, 4, 6, 8, 10.5], 0],
];

function addStrips() {
  strips.forEach(([file, shots, row]) => {
    const link = $(`.film[href="${file}"]`);
    const strip = document.createElement("div");
    strip.className = "strip";
    strip.setAttribute("role", "toolbar");
    strip.setAttribute(
      "aria-label",
      link.getAttribute("aria-label") + " from a selected shot"
    );
    const chapters = link.dataset.chapters?.split(" ");
    for (const [col, start] of shots.entries()) {
      const time = stamp(start);
      const button = document.createElement("button");
      const label = chapters ? chapters[col] + ", " : "";
      button.setAttribute("aria-label", label + "Play from " + time);
      if (chapters) button.dataset.chapter = chapters[col];
      button.dataset.time = time;
      button.tabIndex = col === 0 ? 0 : -1;
      button.style.backgroundPosition =
        (100 * col) / 5 + "% " + (100 * row) / 3 + "%";
      button.onclick = () => openFilm(link, start);
      button.onfocus = () => {
        for (const sibling of strip.children)
          sibling.tabIndex = sibling === button ? 0 : -1;
      };
      button.onkeydown = event => {
        if (event.altKey || event.metaKey || event.ctrlKey) return;
        if (event.key === "ArrowLeft")
          (button.previousElementSibling ?? strip.lastChild).focus();
        else if (event.key === "ArrowRight")
          (button.nextElementSibling ?? strip.firstChild).focus();
        else if (event.key === "Home") strip.firstChild.focus();
        else if (event.key === "End") strip.lastChild.focus();
        else if (
          (event.key === "ArrowUp" || event.key === "ArrowDown") &&
          strip.firstChild.offsetTop !== strip.lastChild.offsetTop
        )
          strip.children[(col + 3) % 6].focus();
        else return;
        event.preventDefault();
      };
      strip.append(button);
    }
    link.parentElement.after(strip);
    previewShots(link, file, strip);
  });
}

// The Why continues from its sunrise poster until the first subtitle.
previewShots($(".wide"), "the-why.mp4");

// A filmstrip preview packs six 36-frame cuts at 24 fps. Download only
// on hover or keyboard focus. The full film starts at the source time.
function previewShots(link, file, strip) {
  const video = document.createElement("video");
  video.muted = video.playsInline = true;
  video.setAttribute("aria-hidden", "true");
  let loading, timer, request, active;
  function stop() {
    clearTimeout(timer);
    cancelAnimationFrame(request);
    active = null;
    video.pause();
    link.classList.remove("previewing");
  }
  async function load() {
    const response = await fetch("preview/" + file);
    if (!response.ok) throw new Error("Missing preview");
    video.src = URL.createObjectURL(await response.blob());
    link.append(video);
  }
  async function preview(target, start, duration) {
    try {
      loading ??= load();
      await loading;
      if (dialog.open || document.hidden || active !== target) return;
      // Firefox can stall when seeking from end-of-stream to zero.
      if (video.ended && !start) video.load();
      else video.currentTime = start;
      await video.play();
      if (active !== target) return;
      link.classList.add("previewing");
      if (!duration) return;
      const end = start + duration - 1 / 24;
      function tick() {
        if (video.paused) return;
        if (video.currentTime >= end) {
          video.pause();
          video.currentTime = end;
          return;
        }
        request = requestAnimationFrame(tick);
      }
      request = requestAnimationFrame(tick);
    } catch {
      // Retry a failed fetch on the next hover. The still and film also
      // work on devices that don't allow playback without a click.
      if (!video.src) loading = undefined;
    }
  }
  function hover(target, start, duration) {
    function enter(event) {
      if (
        !canHover.matches ||
        navigator.connection?.saveData ||
        (strip && inline) ||
        dialog.open
      )
        return;
      if (event.type === "focus" && !target.matches(":focus-visible")) return;
      clearTimeout(timer);
      cancelAnimationFrame(request);
      active = target;
      timer = setTimeout(
        () => preview(target, start, duration),
        loading ? 40 : 240
      );
    }
    function leave() {
      if (active !== target) return;
      clearTimeout(timer);
      active = null;
      // Keep the picture visible while crossing the gap between two shots.
      timer = setTimeout(stop, 80);
    }
    target.addEventListener("pointerenter", enter);
    target.addEventListener("pointerleave", leave);
    target.addEventListener("focus", enter);
    target.addEventListener("blur", leave);
    target.addEventListener("click", stop);
  }
  if (!strip) hover(link, 0);
  if (strip)
    Array.from(strip.children).forEach((shot, i) => hover(shot, 1.5 * i, 1.5));
  canHover.addEventListener("change", stop);
  dialog.addEventListener("beforetoggle", stop);
  link.closest(".premiere, .panorama").addEventListener("stoppreview", stop);
  document.addEventListener("visibilitychange", stop);
}

$("#close").onclick = () => dialog.close();
dialog.addEventListener("close", () => {
  if (!dialog.open && !inline) playback?.abort();
});
document.addEventListener("visibilitychange", () => {
  if (document.hidden && dialog.open) feature.pause();
});
// Keep the tabs in a fixed order when changing the featured film.
// With scripting off, the posters remain ordinary playable links.
const program = $(".program");
const panels = Array.from(document.querySelectorAll(".premiere"));
program.style.setProperty("--count", panels.length);
const titleOf = panel =>
  panel.querySelector("h3").textContent.trim().replace(/\s+/g, " ");
const tabs = panels.map((panel, index) => {
  const link = panel.querySelector(".film");
  const tab = document.createElement("button");
  tab.id = "choose-" + panel.id;
  tab.setAttribute("role", "tab");
  tab.setAttribute("aria-controls", panel.id);
  tab.style.setProperty("--poster", `url("${link.querySelector("img").src}")`);
  const name = link.dataset.tabTitle ?? titleOf(panel);
  tab.setAttribute("aria-label", name);
  tab.dataset.short = link.dataset.tabShort ?? name;
  const label = document.createElement("span");
  label.textContent = name;
  tab.append(label);
  tab.onclick = () => select(index);
  tab.onkeydown = event => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const next = {
      ArrowLeft: (index + tabs.length - 1) % tabs.length,
      ArrowRight: (index + 1) % tabs.length,
      Home: 0,
      End: tabs.length - 1,
    }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    tabs[next].focus();
    select(next);
  };
  panel.setAttribute("role", "tabpanel");
  panel.setAttribute("aria-labelledby", tab.id);
  link.setAttribute("role", "button");
  link.onclick = event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey)
      return;
    event.preventDefault();
    openFilm(link);
  };
  link.onkeydown = event => {
    if (event.key !== " ") return;
    event.preventDefault();
    if (!event.repeat) link.click();
  };
  program.append(tab);
  return tab;
});
function linkedPanel() {
  const url = new URL(location.href);
  return (
    panels.find(p => p.id === url.hash.slice(1)) ??
    panels.find(p => p.id === url.searchParams.get("film"))
  );
}
let test = linkedPanel()
  ? null
  : defaultFilm(
      "showcase",
      panels.map(p => p.querySelector(".film").href)
    );
const initialPanel = panels[test?.index ?? 0];
let selected, exposure;
function select(index, updateUrl = true) {
  const next = panels[index];
  if (updateUrl) {
    const url = new URL(location.href);
    url.searchParams.set("film", next.id);
    url.hash = "showcase";
    history.replaceState(history.state, "", url);
  }
  if (selected === next) return;
  if (selected) {
    test = null;
    exposure?.disconnect();
    if (dialog.open) dialog.close();
    selected.dispatchEvent(new Event("stoppreview"));
    inline?.close();
  }
  panels.forEach((panel, i) => {
    panel.hidden = panel !== next;
    tabs[i].tabIndex = panel.hidden ? -1 : 0;
    tabs[i].setAttribute("aria-selected", String(!panel.hidden));
  });
  program.style.setProperty("--film", index);
  if (selected) {
    const direction = index > panels.indexOf(selected) ? 1 : -1;
    next.animate(
      [
        { opacity: 0.45, translate: direction * 9 + "px" },
        { opacity: 1, translate: "0px" },
      ],
      { duration: 270, easing: "cubic-bezier(.2,0,.2,1)" }
    );
  }
  selected = next;
}
function fromLocation() {
  select(panels.indexOf(linkedPanel() ?? initialPanel), false);
}
fromLocation();
addEventListener("popstate", fromLocation);
program.hidden = false;
addStrips();

// Count the default poster even if nobody presses Play. A page load or a
// thumbnail further down the page is not an exposure.
if (test) {
  const screen = selected.querySelector(".screening");
  exposure = new IntersectionObserver(
    ([entry]) => {
      if (entry.intersectionRatio < 0.45 || document.hidden) return;
      test?.show();
      exposure.disconnect();
      exposure = null;
    },
    { threshold: 0.45 }
  );
  function observeScreen() {
    exposure?.disconnect();
    if (test && !document.hidden) exposure?.observe(screen);
  }
  document.addEventListener("visibilitychange", observeScreen);
  observeScreen();
}

// On reload, restore the fragment after the browser restores its saved scroll
// offset. Leave Back and Forward alone so visitors return to their own place.
if (location.hash === "#showcase") {
  const poster = selected.querySelector(".film img");
  poster.fetchPriority = "high";
  poster.loading = "eager";
  const navigation = performance.getEntriesByType("navigation")[0]?.type;
  function showGallery() {
    if (location.hash === "#showcase")
      $("#showcase").scrollIntoView({ behavior: "instant", block: "start" });
  }
  if (navigation === "reload")
    addEventListener("pageshow", () => requestAnimationFrame(showGallery), {
      once: true,
    });
  else if (navigation !== "back_forward") showGallery();
}

function openFilm(link, start) {
  // A play request can precede the observer callback, especially on mobile.
  test?.show();
  selected.dispatchEvent(new Event("stoppreview"));
  if (inline) {
    if (start === undefined) inline.toggle();
    else inline.seek(start);
    return;
  }
  if (mobile.matches && dialog.showModal) {
    openMobile(link, start ?? 0);
    return;
  }
  inline = playInline(link, start ?? 0);
}

// The picture is always a play/pause target. Only the separate expand
// button can enter fullscreen. Use the floating player's transport icons.
function playInline(link, start) {
  const wrap = link.parentElement;
  const title = titleOf(selected);
  const video = document.createElement("video");
  video.playsInline = true;
  video.className = "inline-film";
  video.setAttribute("aria-label", title);
  const tools = document.createElement("div");
  tools.className = "tools film-controls";
  function button(id, handler) {
    const b = $(id).cloneNode(true);
    b.removeAttribute("id");
    b.disabled = false;
    b.onclick = handler;
    tools.append(b);
    return b;
  }
  const play = button("#playMovie", toggle);
  const clock = document.createElement("span");
  clock.textContent = stamp(start);
  const seek = document.createElement("input");
  seek.type = "range";
  seek.step = "any";
  seek.min = seek.value = "0";
  seek.disabled = true;
  seek.setAttribute("aria-label", "Seek " + title);
  clock.setAttribute("aria-hidden", "true");
  tools.append(clock, seek);
  const mute = button("#mute", () => {
    video.muted = !video.muted;
  });
  mute.hidden = selected.id === "shader-mode";
  const expand = button("#expand", async () => {
    try {
      await video.requestFullscreen();
    } catch {
      video.webkitEnterFullscreen?.();
    }
  });
  expand.hidden = !(document.fullscreenEnabled || video.webkitEnterFullscreen);
  video.onfullscreenchange = () => {
    video.controls = document.fullscreenElement === video;
  };
  wrap.append(video, tools);

  const shots = Array.from(selected.querySelectorAll(".strip button"));
  const times = strips.find(([file]) => file === link.getAttribute("href"))[1];
  let timer, frame, shot, currentSecond;
  function show() {
    tools.classList.remove("idle");
    clearTimeout(timer);
    if (!video.paused)
      timer = setTimeout(() => tools.classList.add("idle"), 1800);
  }
  function update() {
    const time = video.currentTime;
    if (!Number.isFinite(video.duration)) return;
    if (seek.disabled || +seek.max !== video.duration) {
      seek.disabled = false;
      seek.max = video.duration;
    }
    seek.value = time;
    seek.style.setProperty("--progress", (100 * time) / video.duration + "%");
    if (Math.floor(time) !== currentSecond) {
      currentSecond = Math.floor(time);
      const label = stamp(time);
      clock.textContent = label;
      seek.setAttribute(
        "aria-valuetext",
        label + " of " + link.querySelector("i").dataset.duration
      );
    }
    let i = times.length - 1;
    while (i >= 0 && time + 0.001 < times[i]) i--;
    if (shots[i] !== shot) {
      shot?.removeAttribute("aria-current");
      shot = shots[i];
      shot?.setAttribute("aria-current", "true");
    }
  }
  function follow() {
    cancelAnimationFrame(frame);
    if (!video.paused && !tools.classList.contains("idle") && !document.hidden)
      frame = requestAnimationFrame(follow);
    update();
  }
  function toggle() {
    if (video.paused) video.play().catch(() => {});
    else video.pause();
  }
  function controls() {
    const action = video.paused ? "Play" : "Pause";
    play.title = action;
    link.setAttribute("aria-label", action + " " + title);
    play.setAttribute("aria-label", action + " " + title);
    play.classList.toggle("running", !video.paused);
    mute.title = video.muted ? "Unmute" : "Mute";
    mute.setAttribute("aria-pressed", String(video.muted));
    show();
    follow();
  }
  seek.oninput = () => {
    playback.seek(seek.valueAsNumber);
    show();
    update();
  };
  wrap.onkeydown = event => {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    if (event.target === seek && event.key === " ") {
      if (!event.repeat) toggle();
    } else if (
      [link, seek].includes(event.target) &&
      ["ArrowLeft", "ArrowRight"].includes(event.key)
    ) {
      const time = video.readyState ? video.currentTime : seek.valueAsNumber;
      playback.seek(Math.max(0, time + (event.key === "ArrowLeft" ? -5 : 5)));
    } else return;
    event.preventDefault();
    show();
  };
  wrap.onpointermove = wrap.onfocusin = () => {
    const idle = tools.classList.contains("idle");
    show();
    if (idle) follow();
  };
  video.onplay = video.onpause = video.onvolumechange = controls;
  video.ondurationchange = video.onseeked = video.ontimeupdate = update;
  video.onloadeddata = () => wrap.classList.add("started");
  video.onended = () => {
    if (replayLoop(video, link)) return;
    const focus = tools.contains(document.activeElement);
    close();
    if (focus) link.focus({ preventScroll: true });
  };
  function suspend() {
    if (document.hidden) video.pause();
  }
  document.addEventListener("visibilitychange", suspend);
  const observer = new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting && !document.fullscreenElement) video.pause();
  });
  observer.observe(wrap);
  function close() {
    observer.disconnect();
    document.removeEventListener("visibilitychange", suspend);
    wrap.onkeydown = wrap.onpointermove = wrap.onfocusin = null;
    video.onplay = video.onpause = video.onended = video.onvolumechange = null;
    video.ondurationchange =
      video.ontimeupdate =
      video.onseeked =
      video.onloadeddata =
        null;
    cancelAnimationFrame(frame);
    clearTimeout(timer);
    playback.abort();
    shot?.removeAttribute("aria-current");
    wrap.classList.remove("started");
    link.setAttribute("aria-label", "Play " + title);
    tools.remove();
    video.remove();
    inline = undefined;
  }
  function failed() {
    close();
    const fallback = document.createElement("a");
    fallback.href = link.href;
    fallback.className = "fallback";
    fallback.textContent = "Open MP4";
    fallback.setAttribute("aria-label", "Open " + title + " MP4");
    wrap.append(fallback);
  }
  wrap.querySelector(".fallback")?.remove();
  controls();
  playMovie(video, link, start, failed);
  return {
    close,
    toggle,
    seek(seconds) {
      if (!video.readyState) playMovie(video, link, seconds, failed);
      else {
        video.currentTime = seconds;
        if (video.paused) toggle();
        show();
      }
    },
  };
}
