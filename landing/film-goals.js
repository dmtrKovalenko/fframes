const filmName = file => new URL(file, document.baseURI).pathname.slice(1, -4);
const counted = new Set();
const experiments = { review: "review-v1", showcase: "showcase-v1" };

function once(name, props, interactive = true) {
  const key = [name, props.from, props.film].join("/");
  if (counted.has(key)) return;
  counted.add(key);
  window.plausible?.(name, { props, interactive });
}

// Each player has its own draw. Store only a film name so reloading, reordering
// the tabs or opening another tab won't move a visitor between variants.
export function defaultFilm(from, files) {
  const experiment = experiments[from];
  if (!experiment) return null;
  const films = files.map(filmName);
  const key = "fframes." + experiment;
  let film;
  try {
    film = localStorage.getItem(key);
    if (!films.includes(film)) {
      film = films[Math.floor(Math.random() * films.length)];
      localStorage.setItem(key, film);
    }
  } catch {
    // Keep the original selection and leave this visit out of the test.
    return null;
  }

  const props = { from, film, variant: experiment + "/" + film };
  let shown = false;
  return {
    index: films.indexOf(film),
    show() {
      if (shown || document.hidden) return;
      shown = true;
      once("Default film shown", props, false);
    },
    finish(playback) {
      if (shown && !document.hidden)
        once("Default film watched", { ...props, playback }, false);
    },
  };
}

// A source change resets video.played. Keep the ranges across HLS / MP4
// fallback and merge overlaps so repeated shots never inflate coverage.
function rememberRanges(video, ranges) {
  const played = video.played;
  for (let i = 0; i < played.length; i++)
    ranges.push([played.start(i), played.end(i)]);
}

function coverage(video, previous) {
  const ranges = previous.slice();
  rememberRanges(video, ranges);
  ranges.sort((a, b) => a[0] - b[0]);
  let seconds = 0,
    end = 0,
    tail = 0;
  for (const [start, stop] of ranges) {
    if (start > end) tail = start;
    seconds += Math.max(0, stop - Math.max(start, end));
    end = Math.max(end, stop);
  }
  const duration = video.duration;
  const full = seconds >= duration * 0.95;
  // Allow for initial timestamps and audio padding, but require real playback
  // of the opening and the final half-second. Seeking to the end isn't enough.
  const throughEnd =
    full &&
    ranges[0]?.[0] <= 0.25 &&
    tail <= duration - 0.5 &&
    end >= duration - 0.1;
  return { full, throughEnd };
}

export function filmGoals(video, file, from, automatic, signal, test) {
  const film = filmName(file);
  const props = { film, from };
  const intro = film === "made-of-motion" || film === "fframes-demo";
  const previous = [];
  function played() {
    if (video.paused || video.readyState < 2) return;
    if (!automatic()) once("Film play", props);
    if (intro && !video.muted && video.volume > 0) once("Intro unmuted", props);
  }
  // Capture ended before teardown or an automatic loop. A partial finish
  // must not consume the experiment goal if the visitor later watches it all.
  const options = { signal, capture: true };
  video.addEventListener("volumechange", played, options);
  video.addEventListener("playing", played, options);
  video.addEventListener(
    "ended",
    () => {
      if (!video.ended) return;
      const { full, throughEnd } = coverage(video, previous);
      const auto = automatic();
      const playback = auto ? "autoplay" : "manual";
      once(
        intro ? "Intro finished" : "Film finished",
        { ...props, playback, watched: full ? "95%+" : "partial" },
        !auto
      );
      if (throughEnd) test?.finish(playback);
    },
    options
  );
  return {
    remember: () => rememberRanges(video, previous),
    error: () =>
      once("Film error", { ...props, reason: "playback failed" }, false),
  };
}
