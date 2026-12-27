// The parts of an animation library this video needs: easings, a spring, keyframes.

const bezier = (x1, y1, x2, y2) => {
  const axis = (a, b, u) =>
    3 * a * u * (1 - u) ** 2 + 3 * b * u * u * (1 - u) + u ** 3;
  return x => {
    if (x <= 0) return 0;
    if (x >= 1) return 1;
    let lo = 0;
    let hi = 1;
    for (let i = 0; i < 24; i++) {
      const mid = (lo + hi) / 2;
      if (axis(x1, x2, mid) < x) lo = mid;
      else hi = mid;
    }
    return axis(y1, y2, (lo + hi) / 2);
  };
};

export const easeIn = bezier(0.42, 0, 1, 1);
export const easeOut = bezier(0, 0, 0.58, 1);
export const easeInOut = bezier(0.42, 0, 0.58, 1);

/** A damped spring from 0 to 1, a function of seconds. */
export const spring = (stiffness, damping, mass = 1) => {
  const w0 = Math.sqrt(stiffness / mass);
  const zeta = damping / (2 * Math.sqrt(stiffness * mass));
  const wd = w0 * Math.sqrt(1 - zeta * zeta);
  const solve = s =>
    1 -
    Math.exp(-zeta * w0 * s) *
      (Math.cos(wd * s) + ((zeta * w0) / wd) * Math.sin(wd * s));
  solve.isSpring = true;
  return solve;
};

/** Keyframes [start, end, from, to, easing]; a spring has no end (null). */
export const timeline =
  (...keys) =>
  t => {
    let key = keys[0];
    for (const k of keys) if (t >= k[0]) key = k;
    const [start, end, from, to, ease] = key;
    if (t <= start) return from;
    const p = ease.isSpring
      ? ease(t - start)
      : ease((t - start) / (end - start));
    return from + (to - from) * p;
  };
