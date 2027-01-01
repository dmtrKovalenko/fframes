const $ = selector => document.querySelector(selector);
const track = (name, props) => window.plausible?.(name, { props });
const dialog = $("dialog");

function animateSvg(root) {
  for (const effect of root.querySelectorAll("animate, animateTransform"))
    effect.beginElement?.();
}
// Each link runs its own copy of the same SVG arrow animation.
const slide = $('use[href="#arrows"] animate');
for (const arrow of document.querySelectorAll('use[href="#arrows"]')) {
  if (!arrow.firstElementChild) arrow.append(slide.cloneNode());
  const link = arrow.closest("a");
  link.addEventListener("pointerenter", () => animateSvg(link));
  link.addEventListener("focus", () => animateSvg(link));
}
// Listen on the document so the mobile dialog and the changing Sources
// link use their current destination. Only repository visits count as the CTA.
function trackLink(event) {
  if (event.type === "auxclick" && event.button !== 1) return;
  const link = event.target.closest("a");
  if (!link?.host || link.host === location.host) return;
  const area = link.closest("header, section, footer, dialog");
  const placement = area?.id || area?.localName || "hero";
  if (link.href === "https://github.com/dmtrKovalenko/fframes") {
    track("GitHub click", { placement });
  } else {
    track("Outbound click", {
      location: placement,
      host: link.host,
      path: link.pathname,
    });
  }
}
document.addEventListener("click", trackLink);
document.addEventListener("auxclick", trackLink);
function setupTerminal() {
  const copy = $(".copy");
  const label = copy.querySelector("span");
  // Include the link in plain text. Show it for manual copying if access fails.
  const url = $(".prompt span");
  url.textContent = " (" + $(".prompt a").href + ")";
  let timeout;
  let revision = 0;
  function reset() {
    revision++;
    clearTimeout(timeout);
    delete copy.dataset.copied;
    label.textContent = "Copy";
  }
  $(".methods").addEventListener("change", () => {
    url.hidden = true;
    reset();
  });
  copy.hidden = false;
  copy.onclick = async () => {
    const method = $(".methods :checked");
    const lines = $(".command ." + method.value);
    const text = Array.from(lines.querySelectorAll("p, code"), line =>
      line.textContent.trim().replace(/\s+/g, " ")
    ).join("\n");
    reset();
    const request = revision;
    try {
      await navigator.clipboard.writeText(text);
      track("Copy command", { command: method.value });
      if (request !== revision) return;
      url.hidden = true;
      copy.dataset.copied = "";
      label.textContent = "Copied";
      animateSvg(copy);
    } catch {
      if (request !== revision) return;
      url.hidden = method.value !== "prompt";
      window.getSelection().selectAllChildren(lines);
      label.textContent = "Selected";
    }
    timeout = setTimeout(reset, 2200);
  };
}

setupTerminal();

// Fan copies of the face around a common pivot just below the star.
const slices = $(".star-slices");
const face = slices.firstElementChild;
for (let i = 1; i <= 16; i++) {
  const slice = face.cloneNode(true);
  const angle = 6 - 2 * i;
  slice.setAttribute("transform", `rotate(${angle})`);
  slice.firstElementChild.setAttribute(
    "values",
    `${angle};-8;${10 - 2.5 * i};${angle}`
  );
  if (i > 4) slice.setAttribute("fill", "#202126");
  slices.prepend(slice);
}

function animateOnEntry(target, threshold, run = animateSvg) {
  new IntersectionObserver(
    ([entry], observer) => {
      if (entry.intersectionRatio < threshold) return;
      run(entry.target);
      observer.disconnect();
    },
    { threshold }
  ).observe(target);
}
animateOnEntry($(".chart"), 0.18);
animateOnEntry($(".star-art"), 0.6);

// One drop per GPU export. Work in drop radii so the pinch and splash
// scale with the letter, even when the distance to the next section changes.
function setupInkFall() {
  const ink = $(".ink-fall");
  if (!ink?.pauseAnimations) return;
  const section = $("#engine");
  const unit = $(".export-time span");
  const pool = $(".pool");
  const speck = ink.querySelector("circle");
  const duration = parseFloat($(".export-time").textContent);
  const terminal = measureTerminal();
  // Where the drop joins the letter on each side, with the slope there.
  let left, right;
  // The outline between them, a little inside the ink.
  let seam;

  // The s ends in a ball at the lower left. Find its thickest column and
  // underside in the pixels, because the fallback serif differs per system.
  function measureTerminal() {
    const em = 400;
    const baseline = 300;
    const height = baseline + 0.05 * em;
    const style = getComputedStyle(unit);
    const canvas = document.createElement("canvas");
    canvas.width = em;
    canvas.height = height;
    const context = canvas.getContext("2d");
    context.font = `${style.fontStyle} ${style.fontWeight} ${em}px ${style.fontFamily}`;
    const width = context.measureText("s").width;
    context.fillText("s", 0, baseline);
    const { data } = context.getImageData(0, 0, em, height);
    const inked = (x, y) => data[(y * em + x) * 4 + 3] > 127;
    const underside = [];
    let x = 0;
    let thickest = 0;
    for (let column = 0; column < width; column++) {
      let bottom = height - 1;
      while (bottom > 0 && !inked(column, bottom)) bottom--;
      let top = bottom;
      while (top > 0 && inked(column, top)) top--;
      underside.push(bottom ? (bottom + 1 - baseline) / em : NaN);
      // The 5% margin keeps the drop under the ball, not where it joins the bowl.
      if (column < width * 0.4 && bottom - top > thickest * 1.05) {
        thickest = bottom - top;
        x = column;
      }
    }
    return {
      x: x / em,
      edge: offset => underside[Math.round(x + offset * em)],
    };
  }

  function animate(node, name, stops) {
    const effect = document.createElementNS(ink.namespaceURI, "animate");
    effect.setAttribute("attributeName", name);
    effect.setAttribute("dur", duration + "s");
    effect.setAttribute("repeatCount", "indefinite");
    effect.setAttribute("calcMode", "spline");
    effect.setAttribute("keyTimes", stops.map(([at]) => at).join(";"));
    effect.setAttribute("values", stops.map(([, value]) => value).join(";"));
    const easing = stops.slice(1).map(([, , ease = "0 0 1 1"]) => ease);
    effect.setAttribute("keySplines", easing.join(";"));
    node.append(effect);
  }

  // Walk along the underside of the letter, at most 2.2 radii away and
  // 1.1 radii up, so that the joint never leaves the ink.
  function measureJoints(unitRadius) {
    const step = 0.1;
    const at = x =>
      (terminal.edge(x * unitRadius) - terminal.edge(0)) / unitRadius;
    const joint = side => {
      let x = 0;
      while (Math.abs(x) < 2.2 && at(x + 2 * side * step) > -1.1)
        x += side * step;
      const slope = (at(x + step) - at(x - step)) / (2 * step);
      return { x, y: at(x) - 0.06, slope };
    };
    left = joint(-1);
    right = joint(1);
    seam = "";
    for (let x = right.x; x > left.x; x -= step) seam += `L${x} ${at(x) - 0.2}`;
  }

  // Ink that still belongs to the letter. It leaves the outline along its
  // tangent and turns into a neck. A negative stem hides it in the letter.
  function root(neck, stem) {
    const control = ({ x, y, slope }) => {
      const gap = Math.hypot(Math.abs(x) - neck, y - Math.max(0, stem));
      const reach = (Math.sign(x) * 0.4 * gap) / Math.hypot(1, slope);
      return `${x - reach} ${y - slope * reach}`;
    };
    // The neck tapers from the side of the ball and hugs the bowl.
    const bend = ({ y }, hug) =>
      stem < 0 ? stem - 0.5 : stem - hug * Math.max(0, stem - y);
    const tip = stem + 1.3 * neck;
    return `M${left.x} ${left.y}
      C${control(left)} ${-neck} ${bend(left, 0.4)} ${-neck} ${stem}
      C${-neck} ${tip} ${neck} ${tip} ${neck} ${stem}
      C${neck} ${bend(right, 1)} ${control(right)} ${right.x} ${right.y}
      ${seam}Z`;
  }

  // A drop whose top is as wide as the neck: a point once it breaks off,
  // rounded in free fall.
  function bead(neck, top, y, r, round = 0) {
    const shoulder = neck + 0.55 * r * round;
    const bend = top + (y - top) * 0.35 * (1 - round);
    const side = y - Math.min(0.55 * r, (y - top) * 0.45);
    return `M${-neck} ${top}
      C${-shoulder} ${bend} ${-r} ${side} ${-r} ${y}
      C${-r} ${y + 0.55 * r} ${-0.55 * r} ${y + r} 0 ${y + r}
      S${r} ${y + 0.55 * r} ${r} ${y}
      C${r} ${side} ${shoulder} ${bend} ${neck} ${top}Z`;
  }

  // Both share the neck until it narrows to a point.
  const hanging = (neck, stem, y, r) =>
    root(neck, stem) + bead(neck, stem, y, r);

  function surface(spread, jet, crest, trough) {
    const nodes = [
      [-spread - 3, 0],
      [-spread, -crest],
      [-spread / 2, trough],
      [0, -jet],
      [spread / 2, trough],
      [spread, -crest],
      [spread + 3, 0],
    ];
    let path = `M-13 0H${nodes[0][0]}`;
    for (let i = 1; i < nodes.length; i++) {
      const [x, y] = nodes[i];
      const [prevX, prevY] = nodes[i - 1];
      const mid = (x + prevX) / 2;
      path += `C${mid} ${prevY} ${mid} ${y} ${x} ${y}`;
    }
    return path + "H13V2H-13Z";
  }

  const flat = surface(1, 0, 0, 0);
  animate(pool.querySelector("path"), "d", [
    [0, flat],
    [0.71, flat],
    [0.735, surface(1.9, -0.95, 1.22, 0.35), "0 .4 .6 1"],
    [0.775, surface(3, 2.45, 0.68, 0.42), ".5 0 .5 1"],
    [0.825, surface(4.8, -0.27, 0.36, 0.2)],
    [0.88, surface(6.5, 0.12, 0.15, 0.1)],
    [1, surface(9, 0, 0, 0), ".24 .55 .5 1"],
  ]);

  function fit() {
    const bounds = section.getBoundingClientRect();
    const letter = unit.getBoundingClientRect();
    const style = getComputedStyle(unit);
    const em = parseFloat(style.fontSize);
    const x =
      letter.left +
      parseFloat(style.paddingLeft) +
      terminal.x * em -
      bounds.left;
    // Whole pixels keep the flat edge of the SVG and the painted edge of
    // the next section aligned.
    const gap = Math.round(
      bounds.bottom -
        unit.firstElementChild.getBoundingClientRect().top -
        terminal.edge(0) * em
    );
    const radius = Math.min(em * 0.033, gap / 10);
    if (radius <= 0) return;
    const depth = gap / radius;
    measureJoints(radius / em);
    ink.style.left = x - 13 * radius + "px";
    ink.style.width = 26 * radius + "px";
    ink.style.height = gap + "px";
    ink.setAttribute("viewBox", `-13 0 26 ${depth}`);
    $("#drip-ink").setAttribute("y2", depth);
    pool.setAttribute("transform", `translate(0 ${depth})`);
    const droplet = $(".droplet");
    droplet.replaceChildren();
    speck.replaceChildren();
    const fall = 3.6 + (depth - 3.6) * 0.1;
    const hidden = root(0.4, -1.1);
    const sunk = hidden + bead(0, depth + 3, depth + 3, 0);
    // The ball swells, sags and necks down. After the break the thread
    // recoils into a blunt bump that the letter takes back.
    animate(droplet, "d", [
      [0, hanging(0.4, -1.1, -1, 0.4)],
      [0.2, hanging(0.8, 0, 0.3, 0.82), ".45 0 .75 .75"],
      [0.38, hanging(0.64, 0.35, 1.3, 0.92)],
      [0.54, hanging(0.42, 0.9, 2.3, 1), ".33 .3 .7 .7"],
      [0.62, hanging(0, 1.55, 3.6, 0.98), ".45 .25 .8 .6"],
      [0.645, root(0.42, 0.2) + bead(0, fall - 0.96, fall, 1.08, 1)],
      [
        0.71,
        root(0.4, -0.9) + bead(0, depth - 2.25, depth - 1, 1, 1),
        ".33 .16 .66 .5",
      ],
      [0.726, hidden + bead(0, depth + 1.25, depth + 2.4, 1, 1)],
      [0.73, sunk],
      [1, sunk],
    ]);
    // The breaking thread leaves a small trailing bead. Reuse it
    // for the one thrown back up by the splash.
    const trail = [
      [0, 1.55, 0],
      [0.62, 1.55, 0],
      [0.634, 1.7, 0.18],
      [0.75, depth + 1, 0.18, ".33 .08 .66 .41"],
      [0.754, depth + 1, 0],
      [0.77, depth - 1.8, 0],
      [0.78, depth - 2.55, 0.25],
      [0.81, depth - 3.5, 0.25, ".33 .66 .66 1"],
      [0.87, depth + 0.6, 0.25, ".33 0 .66 .33"],
      [0.88, depth, 0],
      [1, depth, 0],
    ];
    animate(
      speck,
      "cy",
      trail.map(([t, y, , ease]) => [t, y, ease])
    );
    animate(
      speck,
      "r",
      trail.map(([t, , r]) => [t, r])
    );
  }

  let visible = false;
  function sync() {
    if (visible && !document.hidden) ink.unpauseAnimations();
    else ink.pauseAnimations();
    if (!visible) ink.setCurrentTime(0.35 * duration);
  }
  ink.removeAttribute("hidden");
  ink.pauseAnimations();
  new ResizeObserver(fit).observe(section);
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    sync();
  }).observe(ink);
  document.addEventListener("visibilitychange", sync);
  sync();
}
setupInkFall();

// Measure the first four letters without splitting the words or changing their kerning.
function connectStars() {
  const area = $(".closing");
  const stroke = $(".ink-line path");
  const marker = $("#marker");
  let start, end;

  function word(title, bounds) {
    const text = $(title).firstChild;
    const range = document.createRange();
    range.setStart(text, 0);
    range.setEnd(text, 4);
    const rect = range.getBoundingClientRect();
    const size = parseFloat(getComputedStyle(text.parentElement).fontSize);
    const left = rect.left - bounds.left - size * 0.08;
    const top = rect.top - bounds.top + size * 0.07;
    const width = rect.width + size * 0.22;
    return {
      top,
      size,
      point: (x, y) => `${left + x * width} ${top + y * size}`,
    };
  }

  function draw() {
    const bottom = innerHeight - area.getBoundingClientRect().top;
    const progress = Math.max(0, Math.min(1, (bottom - start) / (end - start)));
    stroke.style.strokeDashoffset = 1 - progress;
    stroke.style.visibility = progress ? "visible" : "hidden";
  }

  function measure() {
    const bounds = area.getBoundingClientRect();
    const a = word("#start-title em", bounds);
    const b = word("#star-title em", bounds);
    const card = $(".terminal").getBoundingClientRect();
    const seam = $("#star").getBoundingClientRect().top - bounds.top;
    const top = card.top - bounds.top;
    const base = card.bottom - bounds.top;
    const edge = (card.right - bounds.left + bounds.width) / 2;
    const bend = bounds.width * 0.53;
    // On narrow screens, carry the stroke down the gutter beside the terminal.
    const connector =
      top > a.top + a.size
        ? `C${a.point(1.16, 1.24)} ${edge - 4} ${top - 38} ${edge} ${top + 8}
         C${edge + 4} ${top + 64} ${edge - 3} ${base - 60} ${edge} ${base - 4}
         C${edge + 3} ${base + 60} ${b.point(1.64, -0.11)} ${b.point(0.62, 0.02)}`
        : `C${bend} ${a.top + a.size * 1.28} ${bend} ${b.top - b.size * 0.09} ${b.point(0.62, 0.02)}`;
    stroke.setAttribute(
      "d",
      `
      M${a.point(0.27, 0.97)}
      C${a.point(0.63, 1.02)} ${a.point(0.87, 0.96)} ${a.point(0.93, 0.71)}
      C${a.point(1.07, 0.25)} ${a.point(1.08, -0.04)} ${a.point(0.51, 0.04)}
      C${a.point(0.09, 0.1)} ${a.point(-0.02, 0.44)} ${a.point(0.005, 0.72)}
      C${a.point(0.03, 1.02)} ${a.point(0.2, 0.96)} ${a.point(0.48, 1.04)}
      ${connector}
      C${b.point(0.06, 0.05)} ${b.point(-0.06, 0.22)} ${b.point(-0.04, 0.71)}
      C${b.point(-0.02, 1.16)} ${b.point(0.88, 1.13)} ${b.point(0.98, 0.64)}
      C${b.point(1.11, 0.04)} ${b.point(0.81, -0.15)} ${b.point(0.33, -0.03)}
    `
    );
    marker.setAttribute("y1", seam - 0.1);
    marker.setAttribute("y2", seam + 0.1);
    stroke.style.strokeWidth = Math.max(2.3, 0.035 * a.size);
    start = a.top + a.size * 0.7;
    end = b.top + b.size + Math.min(innerHeight * 0.2, bounds.width * 0.35);
    draw();
  }

  new ResizeObserver(measure).observe(area);
  new IntersectionObserver(([entry]) => {
    if (entry.isIntersecting) {
      measure();
      window.addEventListener("scroll", draw, { passive: true });
      window.addEventListener("resize", measure);
    } else {
      window.removeEventListener("scroll", draw);
      window.removeEventListener("resize", measure);
    }
  }).observe(area);
}
connectStars();

// Each slice is the same original italic f. Phase offsets make a wave travel
// through the stack. SMIL owns the clock, including in the exported SVG.
function makeDownload(svg) {
  const round = value => Math.round(value * 1e5) / 1e5;
  $("#save-svg").onclick = () => {
    const doc = svg.cloneNode(true);
    doc.removeAttribute("id");
    // Start the file on the chosen frame. A reader without SMIL support
    // sees the same pose, baked into the unanimated attributes.
    const time = svg.getCurrentTime() % 12;
    const live = svg.querySelectorAll("[begin]");
    doc.querySelectorAll("[begin]").forEach((effect, i) => {
      const begin = parseFloat(effect.getAttribute("begin"));
      effect.setAttribute("begin", round((begin - time) % 12) + "s");
      const pose = live[i].parentNode;
      if (effect.getAttribute("attributeName") === "opacity") {
        effect.parentNode.setAttribute(
          "opacity",
          getComputedStyle(pose).opacity
        );
      } else {
        const { angle, matrix } = pose.transform.animVal.getItem(0);
        const transform =
          effect.getAttribute("type") === "rotate"
            ? `rotate(${round(angle)})`
            : `translate(${round(matrix.e)} ${round(matrix.f)})`;
        effect.parentNode.setAttribute("transform", transform);
      }
    });
    const link = document.createElement("a");
    link.download = "fframes-echo.svg";
    link.href = URL.createObjectURL(
      new Blob([new XMLSerializer().serializeToString(doc)], {
        type: "image/svg+xml",
      })
    );
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 10000);
  };
}

// Ease away from either side of a real wrap. The small overshoot gives
// the dive a windup and the jump a soft landing. Skip the initial frame 0.
function loopHeight(time, duration) {
  const loop = Math.max(1, Math.round(time / duration));
  const offset = time - loop * duration;
  const diving = offset < 0;
  // Keep both ends flat for a few frames while the playhead changes sides.
  const t = Math.max(0, Math.abs(offset) - 0.04) / (diving ? 0.46 : 0.54);
  if (t >= 1) return 1;
  return 1 - (1 - t) ** 2 * (1 - (diving ? 2 : 2.85) * t);
}

function setupRuler(seek, fps) {
  const ruler = $(".ruler");
  const dot = $(".thumb");
  const divisions = $(".divisions");
  const last = Number(seek.max);
  const seconds = (last + 1) / fps;
  let marks = [];
  let step, width;
  let frame = 0;
  let rise = 1;

  function paint() {
    if (!width) return;
    let pose = `translate(${(width * frame) / last})`;
    if (rise !== 1) {
      // Stretch in flight, shrink into the ticks, then squash at the apex.
      const size = 1 - Math.max(0, 1 - rise * 1.6) ** 2;
      const stretch = 1 + 0.3 * Math.sin(Math.PI * rise);
      const y = 6 + 54 * (1 - rise);
      pose += ` translate(0 ${y}) scale(${size / stretch} ${size * stretch}) translate(0 -6)`;
    }
    dot.setAttribute("transform", pose);
    // Let the ticks flatten a little ahead of the descending dot.
    const wave = rise * rise * (2 - rise);
    for (const mark of marks) {
      // A bell curve grows and fans the ticks. Its shoulders dip just
      // below the baseline, like the ruler in the fframes motion studies.
      const d = (mark.frame - frame) / (2.7 * step);
      const active = Math.abs(d) < 4;
      if (!active && !mark.active) continue;
      mark.active = active;
      const lift = active ? wave * Math.exp(-0.5 * d * d) : 0;
      const base = 70 - 20 * (1 - 0.66 * d * d) * lift;
      const lean = 11.6 * d * lift;
      const height = mark.height + 16 * lift;
      mark.path.setAttribute("d", `M${mark.x} ${base}l${lean} ${-height}`);
      mark.path.setAttribute("stroke-width", 2 + 2.6 * lift);
      mark.path.setAttribute("stroke-opacity", 0.47 + 0.53 * lift);
    }
  }

  new ResizeObserver(([entry]) => {
    const size = entry.contentRect;
    if (!size.width || !size.height) return;
    const perSecond = Math.max(
      size.width < 115 ? 1 : 2,
      Math.min(8, Math.round(size.width / seconds / 11))
    );
    step = fps / perSecond;
    const count = perSecond * seconds;
    const major = perSecond < 4 ? Math.max(4, 2 * perSecond) : perSecond;
    // Fit the same wave to small tracks without stretching the dot.
    const unit = Math.min(
      size.height / 80,
      Math.max(0.48, size.width / count / 14.4)
    );
    width = size.width / unit;
    ruler.setAttribute("viewBox", `0 0 ${width} 80`);
    marks = [];
    for (let i = 0; i <= count; i++) {
      const frame = Math.min(i * step, last);
      marks.push({
        frame,
        x: (width * frame) / last,
        height: i % major === 0 ? 15 : 7,
        path: document.createElementNS(ruler.namespaceURI, "path"),
        active: true,
      });
    }
    divisions.replaceChildren(...marks.map(mark => mark.path));
    paint();
  }).observe(seek.parentElement);
  return (position, time) => {
    frame = position;
    rise = time === undefined ? 1 : loopHeight(time, seconds);
    paint();
  };
}

async function sculpture() {
  const art = $(".art");
  const image = $(".art img");
  // The external SVG already animates. Mount the same document inline to
  // connect its native clock to the timeline, independently of the wordmark.
  const source = await readSvg(image.src);
  if (!source?.pauseAnimations) return;
  const echo = document.importNode(source, true);
  echo.id = "echo";
  art.replaceChildren(echo);
  makeDownload(echo);
  const seek = $("#seek");
  const fps = 60;
  const frames = Number(seek.max) + 1;
  const drawRuler = setupRuler(seek, fps);
  const toggle = $("#toggle");
  const clock = $("#time");
  let frame = 0;
  let playing = true;
  let visible = true;
  let request;
  const two = n => String(n).padStart(2, "0");
  function draw(playTime) {
    const f = Math.floor(frame);
    seek.value = f;
    // Follow the SVG clock between frames during playback. Seeks stay exact.
    drawRuler(playing ? Math.min(frame, frames - 1) : f, playTime);
    clock.textContent = "00:" + two(Math.floor(f / fps)) + ":" + two(f % fps);
    if (echo.animationsPaused()) echo.setCurrentTime(f / fps);
  }
  function tick() {
    if (dialog.open || document.hidden || !visible) return sync();
    const time = echo.getCurrentTime();
    const n = (time * fps) % frames;
    if (frame !== n) {
      frame = n;
      draw(time);
    }
    request = requestAnimationFrame(tick);
  }
  function sync() {
    cancelAnimationFrame(request);
    toggle.classList.toggle("running", playing);
    toggle.setAttribute(
      "aria-label",
      playing ? "Pause sculpture" : "Play sculpture"
    );
    echo.pauseAnimations();
    if (!visible || dialog.open || document.hidden) {
      // The timeline can remain in view after the sculpture scrolls away.
      drawRuler(seek.valueAsNumber);
      return;
    }
    if (playing) {
      echo.setCurrentTime(frame / fps);
      echo.unpauseAnimations();
      request = requestAnimationFrame(tick);
    }
  }
  toggle.onclick = () => {
    playing = !playing;
    sync();
    // Stop the SVG on the exact frame shown by the timecode and export.
    if (!playing) {
      frame = Math.floor((echo.getCurrentTime() * fps) % frames);
      draw();
    }
  };
  seek.oninput = () => {
    frame = seek.valueAsNumber;
    playing = false;
    sync();
    draw();
  };
  seek.onkeydown = event => {
    if (event.key !== " " || event.altKey || event.metaKey || event.ctrlKey)
      return;
    event.preventDefault();
    if (!event.repeat) toggle.click();
  };
  // Horizontal drag controls time. Vertical touch gestures remain page scroll.
  let drag;
  art.onpointerdown = event => {
    if (!event.isPrimary || event.button !== 0) return;
    art.setPointerCapture(event.pointerId);
    drag = { x: event.clientX, y: event.clientY, frame };
  };
  art.onpointermove = event => {
    if (!art.hasPointerCapture(event.pointerId) || !drag) return;
    const distance = event.clientX - drag.x;
    if (!drag.active) {
      // A finger can drift sideways before the browser takes over a scroll.
      const threshold =
        event.pointerType === "touch"
          ? Math.max(10, Math.abs(event.clientY - drag.y))
          : 5;
      if (Math.abs(distance) < threshold) return;
      drag.active = true;
    }
    if (playing) {
      playing = false;
      sync();
    }
    const position = drag.frame + (frames * distance) / art.clientWidth;
    frame = ((position % frames) + frames) % frames;
    draw();
  };
  art.onlostpointercapture = () => {
    drag = null;
  };
  dialog.addEventListener("close", sync);
  document.addEventListener("visibilitychange", sync);
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    sync();
  }).observe(art);
  art.classList.add("live");
  art.title = "Drag to scrub";
  $(".controls").hidden = false;
  sync();
  draw();
}

// The original footer's two trails separate once the mark appears.
function footerMark(paths) {
  const svg = $(".footer-mark svg");
  paths.forEach((path, i) =>
    svg.children[i].setAttribute("d", path.getAttribute("d"))
  );
  $(".footer-mark img").hidden = true;
  svg.removeAttribute("hidden");
  svg.pauseAnimations();
  svg.setCurrentTime(0);
  animateSvg(svg);
  // Resolve the first pose now. WebKit defers it while the clock is paused.
  svg.setCurrentTime(0);
  animateOnEntry(svg, 0.3, () => svg.unpauseAnimations());
}

async function readSvg(url) {
  try {
    const response = await fetch(url, { cache: "force-cache" });
    if (response.ok)
      return new DOMParser().parseFromString(
        await response.text(),
        "image/svg+xml"
      ).documentElement;
  } catch {
    // Leave the original image in place.
  }
}

// Enhance the stills from the same, unmodified brand asset. Keep the static
// images if the file can't be read or native SVG timing isn't available.
async function animateCover() {
  const still = $("h1 img");
  const word = $("h1 svg");
  if (!word.pauseAnimations) return;
  const source = await readSvg(still.src);
  if (!source) return;
  const paths = source.querySelectorAll("path");
  if (paths.length !== word.childElementCount) return;
  footerMark(paths);
  paths.forEach((path, i) => word.children[i].append(path));
  still.hidden = true;
  word.removeAttribute("hidden");
  if (!location.hash || location.hash === "#top") animateSvg(word);
  word.addEventListener("pointerenter", () => animateSvg(word));
}
sculpture();
animateCover();
