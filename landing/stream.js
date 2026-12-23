// All full films on the homepage share one lazy copy of hls.js.
let hlsLibrary;
function loadHls() {
  hlsLibrary ??= new Promise(resolve => {
    const script = document.createElement("script");
    script.src = "vendor/hls.min.js";
    script.onload = () => resolve(window.Hls);
    script.onerror = () => {
      hlsLibrary = null;
      resolve(null);
    };
    document.head.append(script);
  });
  return hlsLibrary;
}

// The default 5 Mbps ceiling starts a large player at 720p. Let the first
// segment fill the display, then adapt to measured download speeds as usual.
function initialBandwidth(video) {
  const connection = navigator.connection;
  if (connection?.saveData) return 1e6;
  const height =
    (video.clientHeight || video.parentElement.clientHeight) * devicePixelRatio;
  const mbps = height > 720 ? 10 : height > 480 ? 5 : 1.8;
  return Math.min(mbps, connection?.downlink || mbps) * 1e6;
}

const counted = new Set();
function filmGoals(video, file, from, automatic, signal) {
  const film = new URL(file, document.baseURI).pathname.slice(1, -4);
  const intro = film === "made-of-motion" || film === "fframes-demo";
  function once(name, extra, interactive = true) {
    const key = [name, from, film].join("/");
    if (counted.has(key)) return;
    counted.add(key);
    window.plausible?.(name, { props: { film, from, ...extra }, interactive });
  }
  function played() {
    if (video.paused || video.readyState < 2) return;
    if (!automatic()) once("Film play");
    if (intro && !video.muted && video.volume > 0) once("Intro unmuted");
  }
  // Capture ended before teardown. Reaching the end from a chapter counts
  // as a finish, but use played ranges to distinguish a full view.
  const options = { signal, capture: true };
  video.addEventListener("volumechange", played, options);
  video.addEventListener("playing", played, options);
  video.addEventListener(
    "ended",
    () => {
      if (!video.ended) return;
      const ranges = video.played;
      let seconds = 0;
      for (let i = 0; i < ranges.length; i++)
        seconds += ranges.end(i) - ranges.start(i);
      const auto = automatic();
      once(
        intro ? "Intro finished" : "Film finished",
        {
          playback: auto ? "autoplay" : "manual",
          watched: seconds >= 0.95 * video.duration ? "95%+" : "partial",
        },
        !auto
      );
    },
    options
  );
  return () => once("Film error", { reason: "playback failed" }, false);
}

// A session belongs to one video and one selection. Abort it on switch or
// close, even if the library or an MP4 fallback is still on the way.
export function attachFilm(
  video,
  { file, stream, from, start, onAttach, onError, automatic = () => false }
) {
  const session = new AbortController();
  const { signal } = session;
  const reportError = filmGoals(video, file, from, automatic, signal);
  let hls, blob;
  let pending = start;
  let playing = true;
  function detach() {
    video.onloadedmetadata = video.onerror = null;
    hls?.destroy();
    hls = null;
    video.pause();
    video.removeAttribute("src");
    video.load();
    if (blob) URL.revokeObjectURL(blob);
  }
  signal.onabort = detach;

  function failed() {
    if (signal.aborted) return;
    reportError();
    onError?.();
  }
  function metadata(progressive = false) {
    if (progressive) {
      const ranges = video.seekable;
      if (
        !ranges.length ||
        ranges.end(ranges.length - 1) + 0.1 < video.duration
      ) {
        buffer();
        return;
      }
    }
    if (pending) video.currentTime = pending;
    pending = null;
  }
  function useSource(url, error, progressive = false) {
    video.onloadedmetadata = () => metadata(progressive);
    video.onerror = error;
    video.src = url;
    onAttach(playing);
  }
  function remember() {
    // No source yet if HLS is unsupported. Once attached, even a pause
    // at frame zero matters. A queued seek wins over the previous source.
    if (video.src) playing = !video.paused;
    pending ??= video.currentTime;
  }
  // Hosts without byte ranges cannot seek until they have the entire MP4.
  async function buffer() {
    remember();
    detach();
    try {
      const response = await fetch(file, { signal });
      if (!response.ok) throw new Error(response.statusText);
      const data = await response.blob();
      if (signal.aborted) return;
      blob = URL.createObjectURL(data);
      useSource(blob, failed);
    } catch {
      failed();
    }
  }
  function mp4() {
    if (signal.aborted) return;
    remember();
    detach();
    useSource(file, buffer, true);
  }
  async function adaptive() {
    const Hls = await loadHls();
    if (signal.aborted) return;
    if (!Hls?.isSupported()) return native ? useSource(stream, mp4) : mp4();
    hls = new Hls({
      capLevelToPlayerSize: true,
      abrEwmaDefaultEstimateMax: initialBandwidth(video),
      maxBufferLength: 12,
      maxMaxBufferLength: 20,
      backBufferLength: 12,
      startPosition: pending,
    });
    hls.on(Hls.Events.ERROR, (_, data) => {
      if (data.fatal) mp4();
    });
    video.onloadedmetadata = () => metadata();
    hls.loadSource(stream);
    hls.attachMedia(video);
    onAttach(true);
  }

  // Chrome plays HLS without hls.js too, but then nothing limits the quality
  // to the player size or the buffer. Keep the built-in player for WebKit and
  // for browsers without Media Source Extensions.
  const native = video.canPlayType("application/vnd.apple.mpegurl");
  const mse = window.MediaSource || window.ManagedMediaSource;
  if (native && (navigator.vendor.startsWith("Apple") || !mse))
    useSource(stream, mp4);
  else adaptive();
  return {
    abort: () => session.abort(),
    seek(time) {
      if (pending !== null) pending = time;
      else video.currentTime = time;
    },
  };
}
