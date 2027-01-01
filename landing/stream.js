import { filmGoals } from "./film-goals.js";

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

// A session belongs to one video and one selection. Abort it on switch or
// close, even if the library or an MP4 fallback is still on the way.
export function attachFilm(
  video,
  {
    file,
    stream,
    from,
    test,
    start,
    onAttach,
    onError,
    automatic = () => false,
  }
) {
  const session = new AbortController();
  const { signal } = session;
  const goals = filmGoals(video, file, from, automatic, signal, test);
  let hls, blob;
  let pending = start;
  let playing = true;
  let waitingForTab = false;
  function detach() {
    document.removeEventListener("visibilitychange", attached);
    waitingForTab = false;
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
    goals.error();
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
    if (pending !== null && pending !== video.currentTime)
      video.currentTime = pending;
    pending = null;
  }
  // A source can arrive after the viewer switches tabs. Let the player
  // check visibility again on return, even if a fallback replaced the source.
  function attached() {
    waitingForTab = document.hidden;
    if (waitingForTab)
      document.addEventListener("visibilitychange", attached, { once: true });
    else onAttach(playing);
  }
  function useSource(url, error, progressive = false) {
    video.onloadedmetadata = () => metadata(progressive);
    video.onerror = error;
    video.src = url;
    attached();
  }
  function remember() {
    // No source yet if HLS is unsupported. Once attached, even a pause
    // at frame zero matters. A queued seek wins over the previous source.
    if (video.src && !waitingForTab) playing = !video.paused;
    pending ??= video.currentTime;
    goals.remember();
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
    attached();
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
    signal,
    abort: () => session.abort(),
    get currentTime() {
      return pending ?? video.currentTime;
    },
    // Keep transport requests while the library loads, a fallback buffers
    // or playback has to wait for the tab to become visible.
    get paused() {
      return video.src ? video.paused : !playing;
    },
    setPlaying(value) {
      playing = value;
      if (!video.src || waitingForTab) return;
      if (playing) video.play().catch(() => {});
      else video.pause();
    },
    seek(time) {
      if (time === pending) return;
      if (pending === null) {
        video.currentTime = time;
        return;
      }
      pending = time;
      // HLS can already be fetching a chapter before loadedmetadata.
      // Replace its start position even when replay moves back to zero.
      if (hls) {
        hls.config.startPosition = time;
        if (hls.loadingEnabled) hls.startLoad(time);
      }
    },
  };
}
