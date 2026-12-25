import { attachFilm } from "./stream.js";

// Keep the videos mounted. Moving one in the DOM can invalidate WebKit seeks.
const scene = document.querySelector("#review");
const $ = selector => scene.querySelector(selector);
const choices = $(".takes");
const picker = $("#review-film");
const compact = matchMedia(
  "(max-width: 630px), (pointer: coarse) and (max-height: 520px)"
);
const watch = $("#watch-motion");
const viewer = $(".viewer");
const poster = $("#movie img");
const movie = $("#movie");
const play = $("#playMovie");
const range = $("#frame");
const details = $("#timeline-details");
const loop = $("#loopMovie");
const cuts = $(".cuts");
const mute = $("#mute");
const expand = $("#expand");
const status = $("#film-status");
const source = $(".chrome a");
const dialog = document.querySelector("dialog");

const [motionButton, craneButton] = choices.children;
const motion = {
  name: "motion",
  heading: ["Made of", "motion"],
  button: motionButton,
  file: movie.href,
  stream: movie.dataset.stream,
  source: source.href,
  poster: poster.src,
  tracks: $(".tracks img").src,
  video: $("#motion-film"),
  fps: 24000 / 1001,
  last: 488,
  audio: "soundtrack.wav",
  // First frames from EDIT in examples/made-of-motion/src/lib.rs.
  scenes: [
    [0, "Question"],
    [48, "Signal"],
    [93, "Portrait"],
    [153, "ThermalCut"],
    [157, "Orbit"],
    [200, "Code"],
    [220, "CarouselA"],
    [237, "Motion"],
    [253, "CarouselB"],
    [265, "Feeling"],
    [286, "OrbitReturn"],
    [302, "Scatter"],
    [331, "Human"],
    [382, "M"],
    [389, "O"],
    [397, "V"],
    [403, "E"],
    [413, "Fframes"],
  ],
};
const craneLink = document.querySelector("#after-the-rain .film");
const chapters = craneLink.dataset.chapters.split(" ");
const crane = {
  name: "crane",
  heading: ["After the", "Ray Trace"],
  button: craneButton,
  file: craneLink.href,
  stream: craneLink.dataset.stream,
  source: document.querySelector("#after-the-rain .film-info a").href,
  poster: "review/crane-first.webp",
  tracks: "review/crane-tracks.webp",
  video: motion.video.cloneNode(),
  fps: 24,
  last: 1679,
  audio: craneLink.getAttribute("href"),
  scenes: craneLink.dataset.times
    .split(" ")
    .map((t, i) => [i === 0 ? 0 : Math.round(t * 24), chapters[i]]),
};
crane.video.id = "crane-film";
crane.video.setAttribute("aria-label", crane.button.title);
motion.video.after(crane.video);
const takes = [motion, crane];

let current,
  visible = false,
  intent,
  playback,
  request;
const frame = () => range.valueAsNumber;
const two = n => String(n).padStart(2, "0");
function time(n) {
  const seconds = Math.floor(n / current.fps);
  return two(Math.floor(seconds / 60)) + ":" + two(seconds % 60);
}
const position = $("#position");
const frameNumber = $("#current-frame");
const orbit = $(".orbit");

let activeCut;
function drawTracks(take) {
  $(".tracks source").srcset = take.tracks.replace(".webp", "-compact.webp");
  $(".tracks img").src = take.tracks;
  $(".audio-name").textContent = take.audio;
  $("#length").textContent = " / " + time(take.last + 1);
  $("#last-frame").textContent = " / " + take.last;
  range.max = take.last;

  // Keep the ruler, cuts and playhead on the same frame scale.
  const ruler = $(".timecodes");
  const step = Math.round(take.fps) * (take === motion ? 5 : 10);
  ruler.style.setProperty("--step", (100 * step) / take.last + "%");
  ruler.replaceChildren();
  for (let n = 0; n <= take.last + 1; n += step) {
    const label = document.createElement("span");
    if (n + step <= take.last + 1)
      label.style.left = (100 * n) / take.last + "%";
    label.textContent = time(n);
    ruler.append(label);
  }

  activeCut = null;
  cuts.replaceChildren();
  take.scenes.forEach(([start, name], i) => {
    const end = take.scenes[i + 1]?.[0] ?? take.last;
    const button = document.createElement("button");
    button.style.width = (100 * (end - start)) / take.last + "%";
    button.tabIndex = -1;
    button.title = name + "  " + time(start);
    button.setAttribute("aria-label", "Go to " + name + ", " + time(start));
    const label = document.createElement("span");
    label.textContent = name;
    button.append(label);
    button.onclick = () => pauseAt(start);
    cuts.append(button);
  });
}

cuts.onkeydown = event => {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  const button = event.target;
  let next;
  if (event.key === "ArrowRight") next = button.nextElementSibling;
  else if (event.key === "ArrowLeft") next = button.previousElementSibling;
  else if (event.key === "Home") next = cuts.firstElementChild;
  else if (event.key === "End") next = cuts.lastElementChild;
  else return;
  event.preventDefault();
  next?.focus({ preventScroll: true });
  next?.click();
};

// Seek the paused SVG clock by percentage. A 100s scale preserves individual
// frames even in browsers that round SVG seeks to whole milliseconds.
function showProgress() {
  const percent = (100 * frame()) / current.last;
  range.parentElement.style.setProperty("--progress", percent + "%");
  orbit.setCurrentTime?.(percent);
}
function fitOrbit() {
  const w = scene.clientWidth,
    h = scene.clientHeight;
  const p = (x, y) => `${x * w} ${y * h}`;
  const stacked = compact.matches || viewer.offsetWidth > w * 0.6;
  const bottom = 1 - Math.min(0.05, 36 / h);
  const start = p(0.05, stacked ? bottom : 0.64);
  // On phones the film picker spans the heading. Keep the diamond outside it.
  const finish = p(compact.matches ? 0.965 : 0.82, 0.081);
  // Keep the moving part of the orbit clear of the image and the controls.
  const arc = stacked
    ? `C${p(0.57, bottom + 0.02)} ${p(0.964, bottom + 0.01)} ${p(0.967, 1 - 75 / h)}
       C${p(0.978, 0.47)} ${p(0.995, 0.08)} ${finish}`
    : `C${p(0.17, 0.7)} ${p(0.19, bottom)} ${p(0.57, bottom)}
       C${p(0.81, bottom)} ${p(0.934, 0.68)} ${p(0.952, 0.38)}
       C${p(0.963, 0.2)} ${p(0.93, 0.077)} ${finish}`;
  $("#trajectory").setAttribute("d", `M${start}${arc}`);
  $(".orbit path.ribbon").setAttribute(
    "d",
    `M${finish} C${p(0.5, 0.095)} ${p(0.35, 0.86)} ${p(-0.03, 0.88)}
     M${p(-0.03, stacked ? bottom - 0.003 : 0.6)}L${start}`
  );
  orbit.removeAttribute("hidden");
  showProgress();
}
if (orbit.pauseAnimations) {
  orbit.pauseAnimations();
  new ResizeObserver(fitOrbit).observe(scene);
}
function showFrame(n) {
  n = Math.max(0, Math.min(n, current.last));
  range.value = n;
  showProgress();
  const clock = time(n);
  if (position.textContent !== clock) position.textContent = clock;
  frameNumber.textContent = n;
  const index = current.scenes.findLastIndex(([start]) => start <= n);
  const cut = cuts.children[index];
  if (activeCut !== cut) {
    if (activeCut) {
      activeCut.removeAttribute("aria-current");
      activeCut.tabIndex = -1;
    }
    activeCut = cut;
    cut.setAttribute("aria-current", "true");
    cut.tabIndex = 0;
  }
  range.setAttribute(
    "aria-valuetext",
    `${clock}, frame ${n}, ${cut.textContent}`
  );
}

function selectFilm(take, updateUrl = true) {
  const previous = current;
  if (previous) {
    stopFollowing();
    playback?.abort();
    playback = null;
    previous.video.hidden = true;
    previous.button.setAttribute("aria-pressed", "false");
    scene.classList.remove(previous.name);
  }
  if (updateUrl) {
    const url = new URL(location.href);
    url.searchParams.set("review", take.name);
    url.hash = "review";
    history.replaceState(history.state, "", url);
  }
  current = take;
  picker.value = take.name;
  take.button.setAttribute("aria-pressed", "true");
  scene.classList.add(take.name);
  const title = $("#motion-title");
  title.firstChild.textContent = take.heading[0];
  title.querySelector("em").firstChild.textContent = take.heading[1];
  $(".chrome span").textContent = take.button.title;
  source.href = take.source;
  source.setAttribute("aria-label", take.button.title + " sources");
  watch.href = movie.href = take.file;
  movie.dataset.stream = take.stream;
  poster.src = take.poster;
  drawTracks(take);
  showFrame(0);
  status.hidden = true;
  expand.disabled = true;
  take.video.muted = previous ? previous.video.muted : true;
  intent = previous && !navigator.connection?.saveData ? "play" : "auto";
  if (previous && previous !== take) {
    for (const pane of [$(".window"), title])
      pane.animate(
        [
          { opacity: 0, translate: pane === title ? "0 -12px" : "0 -8px" },
          { opacity: 1, translate: "0 0" },
        ],
        { duration: 380, easing: "cubic-bezier(.2,0,.2,1)" }
      );
  }
  sync();
  schedule();
}

function isPlaying() {
  const { video } = current;
  return playback && !video.src ? shouldPlay() : !video.paused;
}

function updateControls() {
  const { video, button } = current;
  const running = isPlaying();
  const action = running ? "Pause" : video.ended ? "Replay" : "Play";
  play.title = action + " film";
  play.setAttribute("aria-label", play.title);
  play.classList.toggle("running", running);
  movie.setAttribute("aria-label", action + " " + button.title);
  const muted = video.muted;
  mute.setAttribute("aria-pressed", String(muted));
  mute.title = muted ? "Unmute" : "Mute";
  watch.querySelector("span").textContent = muted
    ? "Play with sound"
    : "Replay";
  watch.title = "Play from the beginning with sound";
}

function stopFollowing() {
  if (request === undefined) return;
  const { video } = current;
  if (video.cancelVideoFrameCallback) video.cancelVideoFrameCallback(request);
  else cancelAnimationFrame(request);
  request = undefined;
}
function follow(_, info) {
  const { video, fps } = current;
  if (video.paused) return;
  if (!video.seeking) {
    const n = info
      ? Math.round(info.mediaTime * fps)
      : Math.floor(video.currentTime * fps);
    if (n !== frame()) showFrame(n);
  }
  request = video.requestVideoFrameCallback
    ? video.requestVideoFrameCallback(follow)
    : requestAnimationFrame(follow);
}

function fail(take) {
  if (current !== take) return;
  playback?.abort();
  playback = null;
  take.video.hidden = true;
  intent = "pause";
  stopFollowing();
  showFrame(0);
  const link = document.createElement("a");
  link.href = take.file;
  link.textContent = "Open MP4";
  status.replaceChildren(link);
  status.hidden = false;
  expand.disabled = true;
  updateControls();
}
function frameTime() {
  return frame() ? (frame() + 0.5) / current.fps : 0;
}
function load() {
  if (playback) return;
  const take = current;
  status.hidden = true;
  take.video.preload = "auto";
  playback = attachFilm(take.video, {
    file: take.file,
    stream: take.stream,
    from: "review",
    start: frameTime(),
    automatic: () => intent === "auto",
    onAttach: playIfVisible,
    onError: () => fail(take),
  });
}

function shouldPlay() {
  const auto = intent === "auto" && !navigator.connection?.saveData;
  return (
    visible &&
    !document.hidden &&
    !dialog.open &&
    document.querySelector(".inline-film")?.paused !== false &&
    (auto || intent === "play")
  );
}
function playIfVisible() {
  const { video } = current;
  if (!shouldPlay() || !video.paused) return;
  video.play().catch(error => {
    if (current.video === video && error.name === "NotAllowedError") {
      intent = "pause";
      updateControls();
    }
  });
}

function sync() {
  const { video } = current;
  if (shouldPlay()) {
    if (!playback) load();
    else if (video.src) playIfVisible();
  } else if (!video.paused) video.pause();
  updateControls();
}

function seekTo(n) {
  showFrame(n);
  load();
  playback.seek(frameTime());
}
function pauseAt(n) {
  intent = "pause";
  sync();
  stopFollowing();
  seekTo(n);
}
function start() {
  document.querySelector(".inline-film")?.pause();
  intent = "play";
  if (!visible) {
    viewer.scrollIntoView({ block: "center", behavior: "instant" });
    visible = true;
  }
  sync();
}
play.onclick = () => {
  const { video, fps } = current;
  if (isPlaying())
    return pauseAt(Math.max(frame(), Math.floor(video.currentTime * fps)));
  if (frame() === current.last) seekTo(0);
  start();
};
movie.onclick = event => {
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  event.preventDefault();
  play.click();
};
watch.onclick = event => {
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  event.preventDefault();
  current.video.muted = false;
  seekTo(0);
  start();
};
range.oninput = () => seekTo(frame());
details.onclick = () => {
  details.ariaExpanded = String(details.ariaExpanded === "false");
};
$("#back").onclick = () => pauseAt(frame() - 1);
$("#forward").onclick = () => pauseAt(frame() + 1);
$("#rewind").onclick = () => seekTo(frame() - Math.round(current.fps));
$("#skip").onclick = () => seekTo(frame() + Math.round(current.fps));
loop.onclick = () => {
  loop.setAttribute(
    "aria-pressed",
    String(loop.getAttribute("aria-pressed") !== "true")
  );
};
mute.onclick = () => {
  if (!current.video.paused) intent = "play";
  current.video.muted = !current.video.muted;
  updateControls();
};
viewer.onkeydown = event => {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.key === ",") pauseAt(frame() - 1);
  else if (event.key === ".") pauseAt(frame() + 1);
  else if (event.key === " " && [movie, range].includes(event.target)) {
    if (!event.repeat) play.click();
  } else return;
  event.preventDefault();
};

expand.hidden = !(
  document.fullscreenEnabled || motion.video.webkitEnterFullscreen
);
expand.onclick = async () => {
  const { video } = current;
  if (!document.fullscreenEnabled) return video.webkitEnterFullscreen?.();
  try {
    await video.requestFullscreen();
  } catch {
    video.webkitEnterFullscreen?.();
  }
};
for (const take of takes) {
  const { video, fps, last } = take;
  picker.add(new Option(take.button.title, take.name));
  take.button.onclick = () => selectFilm(take);
  // A cached film can briefly lose decoded data when reset to frame zero.
  // The seek can then finish without another loadeddata event.
  function revealFrame(afterSeek) {
    if (take !== current || video.readyState < 2) return;
    if (afterSeek && video.paused)
      showFrame(Math.floor(video.currentTime * fps));
    video.hidden = false;
    expand.disabled = false;
  }
  video.onloadeddata = () => revealFrame(false);
  video.onseeked = () => revealFrame(true);
  // A native transport action changes our intended playback. Autoplay
  // and visibility changes already agree with shouldPlay().
  function nativeControls() {
    return (
      document.fullscreenElement === video || video.webkitDisplayingFullscreen
    );
  }
  video.onplay = () => {
    if (take === current && nativeControls() && !shouldPlay()) intent = "play";
  };
  video.onplaying = () => {
    if (take !== current) return video.pause();
    stopFollowing();
    follow();
    updateControls();
  };
  video.onpause = () => {
    if (take !== current) return;
    if (nativeControls() && !video.ended && !video.error && shouldPlay())
      intent = "pause";
    if (!video.paused) return;
    stopFollowing();
    updateControls();
  };
  video.onended = () => {
    if (take !== current || !video.ended) return;
    // Let the completion goal observe the end before starting another pass.
    if (loop.getAttribute("aria-pressed") === "true" && shouldPlay()) {
      seekTo(0);
      playIfVisible();
      return;
    }
    intent = "pause";
    showFrame(last);
    updateControls();
  };
  video.onvolumechange = updateControls;
  video.onfullscreenchange = () => {
    video.controls = document.fullscreenElement === video;
    if (!video.controls) {
      showFrame(Math.floor(video.currentTime * fps));
      updateControls();
    }
  };
}

new IntersectionObserver(
  ([entry]) => {
    const wasVisible = visible;
    if (entry.intersectionRatio >= 0.45) visible = true;
    if (entry.intersectionRatio < 0.1) visible = false;
    if (visible !== wasVisible) sync();
  },
  { threshold: [0.1, 0.45] }
).observe($(".window"));
document.addEventListener("visibilitychange", sync);
dialog.addEventListener("toggle", sync);
document.addEventListener(
  "play",
  event => {
    if (event.target.matches(".inline-film, #feature")) sync();
  },
  true
);
dialog.addEventListener("close", sync);
let scrollFrame = 0;
let drift = 0,
  target = 0;
function moveLayers() {
  scrollFrame = 0;
  const rect = scene.getBoundingClientRect();
  if (rect.top > innerHeight || rect.bottom < 0) return;
  // Settle once the entire scene fits on screen. On shorter screens
  // a small interval around the center keeps the controls steady.
  const offset = rect.top + rect.bottom - innerHeight;
  const slack = Math.max(0, innerHeight - rect.height);
  const depth =
    (Math.abs(offset) - slack) / (rect.height + innerHeight - slack);
  scene.style.setProperty(
    "--depth",
    Math.sign(offset) * Math.max(0, depth - 0.08)
  );
  drift += (target - drift) * 0.13;
  scene.style.setProperty("--drift", drift);
  if (Math.abs(target - drift) > 0.003) schedule();
}
function schedule() {
  if (!scrollFrame && !compact.matches)
    scrollFrame = requestAnimationFrame(moveLayers);
}
scene.onpointermove = event => {
  if (event.pointerType !== "mouse") return;
  // Keep the player controls still while a visitor is using them.
  target = event.target.closest(".viewer, .film-tools")
    ? drift
    : (2 * event.clientX) / innerWidth - 1;
  schedule();
};
scene.onpointerleave = () => {
  target = 0;
  schedule();
};
addEventListener("scroll", schedule, { passive: true });
addEventListener("resize", schedule);
schedule();

choices.hidden = false;
picker.onchange = () => selectFilm(takes[picker.selectedIndex]);
picker.hidden = false;
$(".dock").hidden = false;
motion.button.setAttribute("aria-pressed", "false");
function fromLocation() {
  const name = new URLSearchParams(location.search).get("review");
  const take = takes.find(take => take.name === name) ?? motion;
  if (current !== take) selectFilm(take, false);
}
fromLocation();
if (location.hash === "#review") {
  poster.fetchPriority = "high";
  poster.loading = "eager";
}
addEventListener("popstate", fromLocation);
