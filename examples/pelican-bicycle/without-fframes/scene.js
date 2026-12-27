// The same film as ../src, drawn on a plain 2D canvas.

import { easeIn, easeInOut, easeOut, spring, timeline } from "./animate.js";

const { PI, sin, cos, sqrt, abs, min, max, hypot, floor, ceil, atan2, exp } =
  Math;
const DEG = PI / 180;
const clamp = (x, a, b) => min(b, max(a, x));

const BELL = 5.5;
const LEAP = 6.5;
const CATCH = 7.5;
const GULP = 8.5;
const WHEELIE = 9.5;

const SPEED = 780;
const CAMERA_STOPS = 9.7;
const CAMERA_BRAKES = 1.5;
const travelled = t => SPEED * t + 450 * max(0, t - WHEELIE) ** 2;
const scrolled = t => {
  const u = clamp(t - CAMERA_STOPS, 0, CAMERA_BRAKES);
  return SPEED * (min(t, CAMERA_STOPS) + u - (u * u) / (2 * CAMERA_BRAKES));
};

const cameraX = timeline(
  [1.8, 3.2, 960, 850, easeInOut],
  [4.2, 5.2, 850, 1010, easeInOut],
  [6.0, 6.9, 1010, 1030, easeInOut],
  [9.0, 10.2, 1030, 960, easeInOut]
);
const cameraY = timeline(
  [1.8, 3.2, 540, 745, easeInOut],
  [4.2, 5.2, 745, 385, easeInOut],
  [6.0, 6.9, 385, 500, easeInOut],
  [9.0, 10.2, 500, 540, easeInOut]
);
const cameraZoom = timeline(
  [1.8, 3.2, 1.0, 2.3, easeInOut],
  [4.2, 5.2, 2.3, 2.0, easeInOut],
  [6.0, 6.9, 2.0, 1.12, easeInOut],
  [7.5, null, 1.12, 1.3, spring(120, 18)],
  [9.0, 10.2, 1.3, 1.0, easeInOut]
);

const acting = {
  tilt: timeline(
    [5.9, null, 0, -9, spring(160, 14)],
    [6.8, 7.4, -9, -30, easeInOut],
    [7.5, null, -30, 9, spring(150, 11)],
    [8.35, 8.6, 9, -24, easeOut],
    [8.95, null, -24, 0, spring(120, 13)]
  ),
  open: timeline([6.75, 7.2, 0, 1, easeOut], [7.5, 7.62, 1, 0, easeIn]),
  bulge: timeline(
    [7.5, null, 0, 1, spring(210, 9)],
    [8.5, 8.8, 1, 0, easeInOut]
  ),
  wide: timeline(
    [5.85, null, 0, 1, spring(300, 16)],
    [7.5, 7.7, 1, 0, easeOut]
  ),
  happy: timeline([8.8, 8.95, 0, 1, easeOut], [9.35, 9.45, 1, 0, easeIn]),
  crouch: timeline(
    [7.5, 7.58, 0, 0.6, easeOut],
    [7.58, null, 0.6, 0, spring(180, 10)],
    [9.15, 9.45, 0, 1, easeInOut],
    [9.5, null, 1, 0, spring(200, 14)]
  ),
  wheelie: timeline([9.5, null, 0, -27, spring(70, 9)]),
};

// ---- canvas helpers: what SVG gives for free ----

let ctx;
const paths = new Map(); // static path data is parsed once
const path = d => {
  let p = paths.get(d);
  if (!p) paths.set(d, (p = new Path2D(d)));
  return p;
};
const group = (setup, content) => {
  ctx.save();
  setup();
  content();
  ctx.restore();
};
const at = (x, y, degrees, sx, sy = sx) => {
  ctx.translate(x, y);
  if (degrees) ctx.rotate(degrees * DEG);
  if (sx !== undefined) ctx.scale(sx, sy);
};
const rotateAround = (degrees, x, y) => {
  ctx.translate(x, y);
  ctx.rotate(degrees * DEG);
  ctx.translate(-x, -y);
};
const paint = (p, { fill, stroke, width, opacity = 1 }) => {
  const before = ctx.globalAlpha;
  ctx.globalAlpha = before * clamp(opacity, 0, 1);
  if (fill) {
    ctx.fillStyle = fill;
    ctx.fill(p);
  }
  if (stroke) {
    ctx.strokeStyle = stroke;
    ctx.lineWidth = width;
    ctx.stroke(p);
  }
  ctx.globalAlpha = before;
};
const fill = (d, color, opacity) => paint(path(d), { fill: color, opacity });
const line = (d, color, width, opacity) =>
  paint(path(d), { stroke: color, width, opacity });
// path data that changes every frame must not go into the cache
const fillOnce = (d, color, opacity) =>
  paint(new Path2D(d), { fill: color, opacity });
const lineOnce = (d, color, width, opacity) =>
  paint(new Path2D(d), { stroke: color, width, opacity });
const ellipse = (x, y, rx, ry, style) => {
  const p = new Path2D();
  p.ellipse(x, y, rx, ry, 0, 0, 2 * PI);
  paint(p, style);
};
const circle = (x, y, r, color, opacity) =>
  ellipse(x, y, r, r, { fill: color, opacity });
const ringAt = (x, y, r, color, width) =>
  ellipse(x, y, r, r, { stroke: color, width });
const rect = (x, y, w, h, color, r = 0) => {
  const p = new Path2D();
  p.roundRect(x, y, w, h, r);
  paint(p, { fill: color });
};
const vertical = (y0, y1, stops) => {
  const g = ctx.createLinearGradient(0, y0, 0, y1);
  for (const [o, c] of stops) g.addColorStop(o, c);
  return g;
};

const camera = { x: 0, y: 0, zoom: 1 };
const layer = (depth, content) =>
  group(() => {
    ctx.translate(960, 540);
    const z = 1 + (camera.zoom - 1) * depth;
    ctx.scale(z, z);
    ctx.translate(
      -960 - (camera.x - 960) * depth,
      -540 - (camera.y - 540) * depth
    );
  }, content);

// ---- surroundings ----

const noise = i => {
  const x = sin(i * 127.1 + 11.7) * 43758.545;
  return x - floor(x);
};
const repeated = (step, offset, margin, item) => {
  const last = ceil((offset + 1920 + margin) / step);
  for (let i = floor((offset - margin) / step); i <= last; i++)
    item(i, i * step - offset);
};

const cloud = i =>
  i % 2 === 0
    ? fill(
        "M0 0 C10 -26 60 -34 86 -18 C104 -54 176 -56 200 -20 C232 -40 286 -26 296 0 C250 10 60 12 0 0 Z",
        "#ffc3a6",
        0.55
      )
    : fill(
        "M0 0 C40 -16 120 -20 170 -12 C230 -30 330 -22 380 0 C300 9 90 9 0 0 Z",
        "#e79ab0",
        0.5
      );

const sailboat = () => {
  fill("M0 -8 L0 -74 C26 -54 40 -30 44 -8 Z", "#fff3df");
  fill("M-6 -8 L-6 -62 C-22 -44 -30 -26 -34 -8 Z", "#ffb199");
  fill(
    "M-42 -4 L52 -4 C46 10 36 14 26 14 L-22 14 C-32 12 -38 6 -42 -4 Z",
    "#5d3b6b"
  );
};

const palm = sway => {
  line("M0 0 C-6 -170 8 -330 62 -470", "#4a2f5a", 26);
  line("M6 -20 C2 -170 16 -330 66 -462", "#6d4470", 7);
  group(
    () => at(62, -470, sway),
    () => {
      fill("M0 0 C-70 -70 -170 -70 -232 14 C-160 -22 -80 -20 0 0 Z", "#2f4a5f");
      fill("M0 0 C70 -80 180 -70 236 22 C160 -24 80 -20 0 0 Z", "#2f4a5f");
      fill(
        "M0 0 C-60 -120 -130 -146 -196 -118 C-120 -100 -60 -60 0 0 Z",
        "#3b6470"
      );
      fill("M0 0 C40 -130 120 -160 190 -128 C116 -106 60 -64 0 0 Z", "#3b6470");
      fill("M0 0 C-70 -10 -132 50 -146 132 C-104 66 -60 30 0 0 Z", "#2f4a5f");
      fill("M0 0 C60 -10 128 40 148 124 C100 66 56 30 0 0 Z", "#2f4a5f");
      circle(-10, 10, 15, "#7a4a4c");
      circle(14, 14, 15, "#93585a");
    }
  );
};

const behind = t => {
  const way = scrolled(t);
  layer(0.04, () => {
    rect(
      -60,
      -60,
      2040,
      1200,
      vertical(-60, 1140, [
        [0, "#4b4a8f"],
        [0.38, "#b2659a"],
        [0.72, "#f58e7c"],
        [1, "#ffc98a"],
      ])
    );
    const glow = ctx.createRadialGradient(1330, 470, 0, 1330, 470, 430);
    glow.addColorStop(0, "rgba(255,241,196,.85)");
    glow.addColorStop(0.35, "rgba(255,208,140,.4)");
    glow.addColorStop(1, "rgba(255,178,122,0)");
    circle(1330, 470, 430, glow);
    circle(1330, 470, 104, "#fff0c2");
    repeated(520, way * 0.03 + t * 6, 400, (i, x) =>
      group(
        () => at(x, 90 + 250 * noise(i), 0, 0.7 + 0.7 * noise(i + 50)),
        () => cloud(i)
      )
    );
  });
  layer(0.12, () =>
    group(
      () => ctx.translate(-way * 0.05, 0),
      () => {
        fill(
          "M-300 562 C-120 470 30 440 190 520 C280 470 420 430 560 562 Z M1500 562 C1660 500 1760 450 1900 505 C2040 460 2240 480 2500 562 Z",
          "#a4648f"
        );
        fill(
          "M-300 562 C-160 520 -40 500 90 562 Z M1720 562 C1860 520 2000 500 2200 562 Z",
          "#87558a"
        );
      }
    )
  );
  layer(0.2, () => {
    rect(
      -300,
      560,
      2520,
      500,
      vertical(560, 1060, [
        [0, "#e98c86"],
        [0.25, "#8a6aa3"],
        [1, "#2f4f8a"],
      ])
    );
    for (let i = 0; i < 26; i++) {
      const k = i / 25;
      const y = 566 + 230 * k ** 1.3;
      const wave = sin(t * (1.6 + noise(i)) + noise(i + 9) * 6.3);
      const half = (26 + 120 * k) * (0.55 + 0.45 * wave);
      const x = 1330 + (noise(i + 31) - 0.5) * (60 + 170 * k);
      lineOnce(
        `M${x - half} ${y}H${x + half}`,
        "#ffe3ae",
        2.5 + 4 * k,
        0.4 + 0.35 * abs(wave)
      );
    }
    repeated(1500, way * 0.1 - 500, 100, (i, x) =>
      group(() => at(x, 584, 3 * sin(t * 1.3 + i)), sailboat)
    );
  });
  layer(0.35, () =>
    repeated(230, way * 0.35, 200, (i, x) =>
      lineOnce(
        `M${x + 10 * sin(t * 1.4 + i)} ${600 + 180 * noise(i)}q22 -13 44 0q22 13 44 0`,
        "#c98fb4",
        4,
        0.45
      )
    )
  );
  layer(0.75, () =>
    repeated(1050, way * 0.72 - 260, 320, (i, x) =>
      group(
        () => at(x, 830, 0, 0.95 + 0.25 * noise(i + 4)),
        () => palm(2.5 * sin(t * 1.7 + i * 2))
      )
    )
  );
  layer(1, () => {
    rect(-400, 812, 2720, 36, "#d79aa0");
    repeated(340, way, 40, (_, x) =>
      lineOnce(`M${x} 818L${x - 24} 846`, "#a8748c", 4)
    );
    rect(-400, 846, 2720, 14, "#8a587e");
    rect(-400, 860, 2720, 500, "#5b4473");
    rect(-400, 860, 2720, 10, "#4a3764");
    repeated(420, way, 240, (_, x) =>
      fillOnce(`M${x} 976h210l-14 16h-212Z`, "#ffdca8")
    );
    repeated(170, way, 20, (_, x) => {
      rect(x - 8, 704, 16, 112, "#f4dccf", 4);
      rect(x + 2, 704, 6, 112, "#d3a9b4");
      circle(x, 700, 13, "#f4dccf");
    });
    rect(-400, 716, 2720, 12, "#ffe9da", 6);
    rect(-400, 760, 2720, 9, "#f4dccf", 4);
  });
};

const inFront = t =>
  layer(1.4, () =>
    repeated(1700, scrolled(t) * 1.6 - 1300, 300, (i, x) =>
      group(
        () => at(x, 1130, 0, 0.9 + 0.35 * noise(i + 77)),
        () =>
          fill(
            "M-20 0 C-120 -40 -200 -40 -260 -96 C-160 -84 -90 -70 -30 -30 C-90 -110 -130 -150 -140 -216 C-80 -160 -40 -110 -10 -50 C-20 -130 -10 -190 20 -250 C36 -180 36 -120 20 -50 C60 -120 100 -160 160 -196 C140 -130 100 -80 44 -28 C110 -70 180 -80 262 -80 C190 -36 120 -30 40 0 Z",
            "#2b2148"
          )
      )
    )
  );

const splash = t => {
  const age = t - LEAP;
  if (age < 0 || age >= 1.1) return;
  const x = 1560 - (scrolled(t) - scrolled(LEAP)) * 0.35;
  const fade = (1 - age / 1.1) ** 0.7;
  for (const delay of [0, 0.16]) {
    const a = max(0, age - delay);
    ellipse(x, 694, 1 + 170 * sqrt(a), 1 + 26 * sqrt(a), {
      stroke: "#ffe6d6",
      width: 5,
      opacity: 0.7 * fade,
    });
  }
  for (let i = 0; i < 16; i++) {
    const vx = (noise(i) - 0.5) * 420;
    const vy = -260 - 330 * noise(i + 40);
    circle(
      x + vx * age,
      min(700, 690 + vy * age + 620 * age * age),
      (4 + 8 * noise(i + 80)) * fade,
      "#ffe6d6"
    );
  }
};

const dust = t => {
  // One path for all puffs: canvas has no group opacity.
  const cloudPath = new Path2D();
  for (let i = 0; i < 18; i++) {
    const born = WHEELIE + i * 0.04;
    const age = (t - born) / 0.75;
    if (age < 0 || age >= 1) continue;
    const x = 655 + travelled(born) - scrolled(t) - 40 * age;
    const y = 872 - (26 + 50 * noise(i)) * age;
    const r = (16 + 40 * sqrt(age)) * (1 - age ** 4);
    cloudPath.moveTo(x + r, y);
    cloudPath.arc(x, y, r, 0, 2 * PI);
  }
  paint(cloudPath, { fill: "#f3cdb9", opacity: 0.45 });
};

const feather = t => {
  const age = t - 9.9;
  if (age < 0) return;
  const swing = sin(age * 3.1);
  group(
    () => {
      at(
        880 + scrolled(12) - scrolled(t) + 85 * swing,
        330 + 190 * age - 16 * cos(age * 6.2),
        28 * swing - 20
      );
      ctx.globalAlpha = min(1, age * 5);
    },
    () => {
      fill("M-62 8 C-40 -26 20 -30 66 -8 C36 16 -20 26 -62 8 Z", "#fffaf2");
      line("M-84 14 C-40 4 10 -4 58 -8", "#c9b3c9", 3);
    }
  );
};

// ---- pelican and bicycle ----

const SIZE = 0.82;
const STAGE = [800, 885];
const WHEEL = 150;
const REAR = [-200, -150];
const FRONT = [255, -150];
const BRACKET = [-5, -138];
const CRANK = 60;
const GEAR = 1.5;
const HIP = [-52, -402];
const THIGH = 168;
const SHIN = 172;

const FEATHER = "#fffaf2";
const SHADE = "#dccbdc";
const TEAL = "#1d9c9c";
const INK = "#33254f";
const STEEL = "#e9e0ea";

const rotated = ([x, y], degrees) => {
  const s = sin(degrees * DEG);
  const c = cos(degrees * DEG);
  return [x * c - y * s, x * s + y * c];
};

const poseAt = t => {
  const crank = travelled(t) / (WHEEL * SIZE * GEAR);
  const crouch = acting.crouch(t);
  const bob = 5 * sin(2 * crank) + 30 * crouch;
  const tilt = acting.tilt(t) + 2.5 * sin(2 * crank - 0.9);
  return {
    t,
    crank,
    bob,
    tilt,
    open: acting.open(t),
    bulge: acting.bulge(t),
    wide: acting.wide(t),
    happy: acting.happy(t),
    wheelie: acting.wheelie(t),
    head: [
      118 + 3 * sin(2 * crank - 1.3) - 0.5 * min(0, tilt) + 14 * crouch,
      -742 + 0.35 * bob + 26 * crouch,
    ],
    stage: [STAGE[0] + travelled(t) - scrolled(t), STAGE[1]],
  };
};

const knee = (hip, ankle) => {
  const dx = ankle[0] - hip[0];
  const dy = ankle[1] - hip[1];
  const d = min(hypot(dx, dy), THIGH + SHIN - 0.5);
  const along = (THIGH ** 2 - SHIN ** 2 + d * d) / (2 * d);
  const out = sqrt(max(0, THIGH ** 2 - along ** 2));
  return [
    hip[0] + (dx * along + dy * out) / d,
    hip[1] + (dy * along - dx * out) / d,
  ];
};

let spokes = "";
for (let i = 0; i < 14; i++) {
  const a = (i * PI) / 7;
  const b = a + (i % 2 === 0 ? 0.16 : -0.16);
  spokes += `M${12 * cos(a)} ${12 * sin(a)}L${134 * cos(b)} ${134 * sin(b)}`;
}

const wheel = (hub, angle) =>
  group(
    () => at(...hub),
    () => {
      ringAt(0, 0, 142, INK, 15);
      ringAt(0, 0, 131, "#ffe9c9", 7);
      group(
        () => ctx.rotate(angle),
        () => {
          line(spokes, STEEL, 2.6);
          rect(96, -7, 22, 14, "#ffb13d", 5);
        }
      );
      circle(0, 0, 14, INK);
      circle(0, 0, 7, STEEL);
    }
  );

const leg = (pose, phase, color, crankColor) => {
  const a = pose.crank + phase;
  const pedal = [BRACKET[0] + CRANK * cos(a), BRACKET[1] + CRANK * sin(a)];
  const foot = 10 + 20 * cos(a - 2.6);
  const heel = rotated([-16, -22], foot);
  const ankle = [pedal[0] + heel[0], pedal[1] + heel[1]];
  const hip = [HIP[0], HIP[1] + pose.bob];
  const k = knee(hip, ankle);
  lineOnce(`M${BRACKET}L${pedal}`, crankColor, 13);
  lineOnce(`M${hip}L${k}L${ankle}`, color, 19);
  circle(...k, 13, color);
  group(
    () => at(...pedal),
    () => {
      rect(-24, -2, 48, 13, INK, 5);
      ctx.rotate(foot * DEG);
      fill(
        "M-28 -24 C-18 -34 -4 -30 6 -24 L64 -10 C70 -6 66 0 58 -1 C50 0 46 2 40 0 C32 3 26 3 20 0 L-20 -4 C-32 -6 -34 -16 -28 -24 Z",
        color
      );
      line("M4 -18 L42 -5 M0 -14 L18 -4", INK, 3, 0.25);
    }
  );
};

const frameTubes = () => {
  line("M-200 -166 L-5 -174 M-200 -134 L-5 -102", INK, 5);
  line("M-200 -150 L-5 -138 M-200 -150 L-66 -322", "#a3264a", 12);
  line(
    "M-5 -138 L-70 -338 M-62 -316 L190 -350 M-5 -138 L204 -296",
    "#dd3b46",
    19
  );
  line("M186 -366 L206 -290", "#dd3b46", 22);
  line("M206 -290 C216 -240 226 -190 255 -150", "#dd3b46", 13);
  line("M-46 -322 L176 -352 M12 -156 L188 -289", "#ff8d84", 4);
  line("M-358 -178 A160 160 0 0 1 -128 -293", TEAL, 9);
  line("M150 -272 A160 160 0 0 1 408 -196", TEAL, 9);
  line("M-70 -338 L-77 -362", STEEL, 11);
  fill(
    "M-140 -380 C-110 -388 -60 -380 -14 -376 C-6 -366 -20 -360 -40 -360 C-70 -354 -110 -342 -132 -352 C-146 -360 -148 -374 -140 -380 Z",
    INK
  );
  line("M186 -366 L178 -400", STEEL, 12);
  line(
    "M178 -400 C200 -424 236 -420 238 -396 C240 -372 200 -380 160 -392",
    STEEL,
    11
  );
};

const chainring = angle =>
  group(
    () => {
      at(...BRACKET);
      ctx.rotate(angle);
    },
    () => {
      circle(0, 0, 37, "#ffb13d");
      ctx.save();
      ctx.setLineDash([5, 6.62]);
      ctx.lineCap = "butt";
      ringAt(0, 0, 37, INK, 5);
      ctx.restore();
      fill(
        "M8 0 L27 -8 L27 8 Z M-4 7 L-6.5 27 L-20.5 19 Z M-4 -7 L-20.5 -19 L-6.5 -27 Z",
        "#a3264a"
      );
      circle(0, 0, 9, STEEL);
    }
  );

const bell = t => {
  const age = t - BELL;
  const shake =
    age >= 0 && age < 0.7 ? 14 * sin(age * 55) * (1 - age / 0.7) : 0;
  group(
    () => at(222, -424, shake),
    () => {
      rect(-4, 0, 8, 14, INK);
      fill("M-23 2 A23 23 0 0 1 23 2 Z", "#ffc94a");
      line("M-13 -6 A15 15 0 0 1 -2 -15", "#fff0c2", 4);
      circle(0, -23, 5, INK);
      for (let i = 0; i < 3; i++) {
        const a = (age - i * 0.125) / 0.45;
        if (a < 0 || a >= 1) continue;
        const r = 34 + 46 * a;
        lineOnce(
          `M${-0.5 * r} ${-0.87 * r}A${r} ${r} 0 0 1 ${0.87 * r} ${-0.5 * r}`,
          "#fff0c2",
          6,
          1 - a
        );
      }
    }
  );
};

const scarf = pose => {
  const ribbon = (length, delay, drop, color) => {
    const top = [];
    const bottom = [];
    for (let i = 0; i <= 14; i++) {
      const k = i / 14;
      const x = 40 - length * k;
      const y =
        -606 +
        drop * k +
        (6 + 24 * k) * sin(pose.t * 11 - k * 5.5 - delay) * sqrt(k);
      const half = 13 + 9 * k;
      top.push(`${x} ${y - half}`);
      bottom.unshift(`${x} ${y + half}`);
    }
    fillOnce(`M${top.join(" ")}L${bottom.join(" ")}Z`, color);
  };
  ribbon(190, 1.1, 34, "#14757f");
  ribbon(235, 0, -8, TEAL);
};

const fishShape = (color, belly) => {
  fill(
    "M58 0 C40 -26 0 -30 -34 -6 L-66 -26 C-58 -8 -58 8 -66 26 L-34 6 C0 30 40 26 58 0 Z",
    color
  );
  fill("M58 0 C36 8 0 12 -34 6 C0 30 40 26 58 0 Z", belly);
  fill("M8 -22 C-2 -42 -16 -42 -24 -36 C-18 -28 -16 -22 -14 -16 Z", color);
};

const head = pose => {
  const { t, open, bulge, wide } = pose;
  const sag = 34 + 92 * max(0, bulge) + 26 * open + 3 * sin(2 * pose.crank - 2);
  const since = t - CATCH;
  const jaw = content => group(() => rotateAround(22 * open, 24, 6), content);
  group(
    () => at(...pose.head, pose.tilt),
    () => {
      group(
        () => at(-34, -8, 5 * sin(t * 13)),
        () =>
          fill(
            "M6 -14 C-30 -26 -56 -22 -80 -6 C-50 -8 -30 -2 -6 6 C-34 2 -56 10 -70 28 C-44 18 -20 18 4 24 Z",
            SHADE
          )
      );
      jaw(() =>
        fillOnce(
          `M22 2 C90 ${8 - 26 * open} 200 ${14 - 22 * open} 278 28 L274 36 L22 14 Z`,
          "#7d2440"
        )
      );
      if (since >= 0 && since < 0.75) {
        const slurp = clamp((since - 0.4) / 0.35, 0, 1);
        group(
          () => at(168, -8 + 60 * slurp, 105 + 16 * sin(since * 38), 0.95),
          () => fishShape("#4f86c6", "#cfe6f5")
        );
      }
      jaw(() => {
        // objectBoundingBox gradient by hand: the box is the bounds of the curve
        const depth = 4 + 0.85 * sag + 18;
        fillOnce(
          `M14 4 C24 ${22 + sag} 120 ${44 + 1.15 * sag} 280 32 C190 22 90 14 14 4 Z`,
          vertical(4, depth, [
            [0, "#ffb13d"],
            [1, "#ee6a35"],
          ])
        );
        if (since > 0 && bulge > 0.3)
          group(
            () =>
              at(
                112 + 5 * sin(t * 23),
                24 + 0.36 * sag,
                14 * sin(t * 31),
                0.85,
                0.8
              ),
            () => {
              // group opacity: the three parts overlap, so they need one path
              const p = new Path2D(
                path(
                  "M58 0 C40 -26 0 -30 -34 -6 L-66 -26 C-58 -8 -58 8 -66 26 L-34 6 C0 30 40 26 58 0 Z"
                )
              );
              p.addPath(
                path(
                  "M8 -22 C-2 -42 -16 -42 -24 -36 C-18 -28 -16 -22 -14 -16 Z"
                )
              );
              paint(p, { fill: "#8c2f2f", opacity: 0.3 * min(1, bulge) });
            }
          );
        lineOnce(
          `M44 24 C60 ${20 + 0.62 * sag} 110 ${34 + 0.72 * sag} 176 32 M70 24 C84 ${20 + 0.34 * sag} 120 ${30 + 0.4 * sag} 160 30`,
          "#c9502f",
          3,
          0.55
        );
        line("M24 10 C100 18 200 24 280 32", "#f7c65a", 8);
      });
      group(
        () => rotateAround(-17 * open, 24, -2),
        () => {
          fill(
            "M18 -24 C90 -22 200 2 288 20 C302 26 300 44 286 42 C280 38 278 34 270 33 C190 22 100 14 18 12 Z",
            "#ffd277"
          );
          fill("M22 4 C110 8 200 20 270 33 C190 24 100 16 18 12 Z", "#f59a3c");
          fill(
            "M278 18 C304 22 304 46 286 43 C280 38 280 30 278 18 Z",
            "#dd5a35"
          );
        }
      );
      circle(0, 0, 47, FEATHER);
      fill(
        "M-6 -12 C0 -36 30 -38 40 -20 C46 -8 40 10 26 12 C10 14 -8 6 -6 -12 Z",
        "#ffd9a8"
      );
      if (
        pose.happy > 0.5 ||
        [1.4, 3.6, 5.3].some(b => t >= b && t < b + 0.12)
      ) {
        line("M2 -11 Q13 -23 24 -11", INK, 5);
      } else {
        circle(13, -13, 12.5 + 4.5 * wide, "#ffffff");
        circle(16 + 2 * wide, -13 - 2 * wide, 8 - 1.2 * wide, INK);
        circle(19 + 2 * wide, -17 - 2 * wide, 2.6, "#ffffff");
      }
      fill(
        "M-51 -16 C-52 -62 -16 -80 16 -70 C42 -62 54 -44 52 -30 C20 -44 -16 -38 -51 -16 Z",
        TEAL
      );
      line("M-34 -36 C-22 -58 6 -64 28 -56", "#ffe9c9", 6);
      line("M-30 -26 C-26 0 -18 24 2 44", INK, 4);
    }
  );
};

const neck = pose => {
  const b = pose.bob;
  const [hx, hy] = pose.head;
  const p = [
    [38, -560 + b],
    [128, -604 + b],
    [12, hy + 66],
    [hx - 8, hy + 12],
  ];
  const d = `M${p[0]}C${p[1]} ${p[2]} ${p[3]}`;
  lineOnce(d, SHADE, 66);
  group(
    () => ctx.translate(5, -2),
    () => lineOnce(d, FEATHER, 54)
  );
  const k = (pose.t - GULP - 0.2) / 0.55;
  if (k >= 0 && k < 1) {
    const u = 1 - k;
    const point = i =>
      k ** 3 * p[0][i] +
      3 * k * k * u * p[1][i] +
      3 * k * u * u * p[2][i] +
      u ** 3 * p[3][i];
    circle(point(0), point(1), 30 + 24 * sin(PI * k), FEATHER);
  }
};

const body = pose =>
  group(
    () => ctx.translate(0, pose.bob),
    () => {
      group(
        () => rotateAround(4 * sin(pose.t * 9), -190, -450),
        () => {
          fill(
            "M-180 -486 L-318 -474 C-306 -462 -300 -456 -290 -454 L-322 -436 C-300 -430 -290 -428 -280 -428 L-300 -404 C-250 -396 -210 -400 -170 -412 Z",
            INK
          );
          fill(
            "M-160 -498 L-272 -478 L-250 -456 L-276 -436 L-240 -424 L-160 -404 Z",
            SHADE
          );
        }
      );
      fill(
        "M96 -556 C140 -500 118 -412 28 -378 C-50 -352 -170 -366 -222 -434 C-214 -500 -120 -588 -20 -604 C30 -612 74 -592 96 -556 Z",
        vertical(-606, -365, [
          [0, "#fffdf8"],
          [0.55, "#fff3ea"],
          [1, "#d9c3dc"],
        ])
      );
    }
  );

const wing = pose => {
  const y = v => v + pose.bob;
  fillOnce(
    `M-96 ${y(-520)} C-150 ${y(-484)} -178 ${y(-450)} -196 ${y(-420)} C-150 ${y(-424)} -130 ${y(-424)} -108 ${y(-428)} C-116 ${y(-414)} -120 ${y(-406)} -128 ${y(-394)} C-70 ${y(-396)} -20 ${y(-404)} 60 ${y(-420)} Z`,
    INK
  );
  // objectBoundingBox gradient of the SVG version: its corners, by hand
  const top = y(-572);
  const [w, h] = [303, -386 - top];
  // in a non-square box the gradient is skewed; this is the equivalent line
  const n = (2 * w * w * h * h) / (w * w + h * h);
  const g = ctx.createLinearGradient(-120, top, -120 + n / w, top + n / h);
  g.addColorStop(0, "#fffaf2");
  g.addColorStop(1, "#cdb9d6");
  const d = `M-92 ${y(-524)} C-70 ${y(-592)} 30 ${y(-588)} 72 ${y(-544)} C104 ${y(-510)} 126 -452 176 -416 C188 -404 178 -386 160 -386 C122 -388 96 -398 70 -418 C20 ${y(-400)} -60 ${y(-404)} -118 ${y(-424)} C-122 ${y(-458)} -112 ${y(-496)} -92 ${y(-524)} Z`;
  fillOnce(d, g);
  lineOnce(d, "#bfa9cb", 3);
  lineOnce(
    `M-84 ${y(-448)} C-50 ${y(-434)} -10 ${y(-432)} 30 ${y(-440)} M-70 ${y(-482)} C-30 ${y(-464)} 0 ${y(-462)} 48 ${y(-472)}`,
    "#bfa9cb",
    5
  );
};

const flyingFish = pose => {
  const u = (pose.t - LEAP) / (CATCH - LEAP);
  if (u < 0 || u >= 1) return;
  const m = rotated([150, 8], pose.tilt);
  const from = [1560, 700];
  const to = [0, 1].map(i => pose.stage[i] + SIZE * (pose.head[i] + m[i]));
  const height = 250;
  const x = from[0] + (to[0] - from[0]) * u;
  const y = from[1] + (to[1] - from[1]) * u - 4 * height * u * (1 - u);
  const slope = to[1] - from[1] - 4 * height * (1 - 2 * u);
  const angle = atan2(slope, to[0] - from[0]) / DEG + 7 * sin(pose.t * 40);
  group(
    () => at(x, y, angle, 0.6 + 0.25 * u, -0.6 - 0.25 * u),
    () => {
      fishShape("#4f86c6", "#cfe6f5");
      circle(34, -7, 6, "#ffffff");
      circle(36, -7, 3.2, INK);
    }
  );
};

const pelican = pose => {
  const roll = travelled(pose.t) / (WHEEL * SIZE);
  const lift = -pose.wheelie / 27;
  group(
    () => at(...pose.stage),
    () => {
      ellipse(20 - 90 * lift, 4, max(1, 330 - 110 * lift), 15, {
        fill: INK,
        opacity: 0.45,
      });
      ctx.scale(SIZE, SIZE);
      rotateAround(pose.wheelie, REAR[0], 0);
      leg(pose, PI, "#b8604a", "#a3264a");
      wheel(REAR, roll);
      wheel(FRONT, roll);
      frameTubes();
      chainring(pose.crank);
      bell(pose.t);
      leg(pose, 0, "#f2913d", STEEL);
      body(pose);
      neck(pose);
      group(
        () => ctx.translate(0, pose.bob),
        () => {
          scarf(pose);
          line("M30 -606 C50 -588 82 -590 100 -612", TEAL, 30);
        }
      );
      head(pose);
      wing(pose);
      line("M164 -392 L138 -399", "#dd3b46", 16);
    }
  );
  flyingFish(pose);
};

export const draw = (context, t) => {
  ctx = context;
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.globalAlpha = 1;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  camera.x = cameraX(t);
  camera.y = cameraY(t);
  camera.zoom = cameraZoom(t);
  behind(t);
  layer(1, () => {
    splash(t);
    pelican(poseAt(t));
    dust(t);
    feather(t);
  });
  inFront(t);
};
