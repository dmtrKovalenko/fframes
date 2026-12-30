import type { FontInfo } from "../renderer";

export type Fonts = ReadonlyMap<string, { info: FontInfo }>;

// Canvas has no font-synthesis property and fakes bold when a family has no
// heavy face. Ask for the face that the player and the native renderer use.
function fontWeight(value: string, family: string, fonts?: Fonts) {
  const weight =
    value === "bold" ? 700 : value === "normal" ? 400 : Number(value);
  const faces = Array.from(fonts?.values() ?? [], font => font.info).filter(
    info => info.name.toLowerCase() === family.toLowerCase()
  );
  const upright = faces.filter(info => info.style.toLowerCase() === "normal");
  if (!faces.length) return weight;
  const usable = upright.length ? upright : faces;
  return Math.min(weight, Math.max(...usable.map(info => info.weight)));
}

// A conservative fast path. Unsupported SVG features are always rasterized by
// the browser as a complete SVG, including any layers already visited here.
const attributes: Record<string, Set<string>> = {
  svg: new Set(["xmlns", "xmlns:xlink", "width", "height", "viewBox", "id"]),
  g: new Set(["id", "transform"]),
  rect: new Set(["id", "x", "y", "width", "height", "transform", "fill"]),
  circle: new Set(["id", "cx", "cy", "r", "transform", "fill"]),
  path: new Set(["id", "d", "transform", "fill"]),
  text: new Set([
    "id",
    "x",
    "y",
    "transform",
    "fill",
    "font-size",
    "font-family",
    "font-weight",
    "text-anchor",
  ]),
  image: new Set([
    "id",
    "x",
    "y",
    "width",
    "height",
    "href",
    "xlink:href",
    "transform",
  ]),
};

function supported(element: Element) {
  const allowed = attributes[element.localName];
  return (
    allowed instanceof Set &&
    element.getAttributeNames().every(name => allowed.has(name))
  );
}

function paint(
  ctx: CanvasRenderingContext2D,
  element: SVGGraphicsElement,
  frames?: Map<string, HTMLCanvasElement>,
  fonts?: Fonts
): boolean {
  if (
    !supported(element) ||
    (element.localName !== "g" && element.childElementCount)
  )
    return false;
  const transform = element.transform.baseVal;
  ctx.save();
  try {
    for (let i = 0; i < transform.numberOfItems; i++) {
      const { a, b, c, d, e, f } = transform.getItem(i).matrix;
      ctx.transform(a, b, c, d, e, f);
    }
    if (element.localName === "g")
      return paintChildren(ctx, element, frames, fonts);
    const fill = element.getAttribute("fill") ?? "black";
    if (fill === "none") return true;
    if (
      !/^(#[0-9a-f]{3,8}|[a-z]+|rgba?\([\d.,% /]+\))$/i.test(fill) ||
      /^(currentcolor|inherit|unset|initial|revert)$/i.test(fill) ||
      !CSS.supports("color", fill)
    )
      return false;
    ctx.fillStyle = fill;
    const x = Number(element.getAttribute("x"));
    const y = Number(element.getAttribute("y"));
    if (!Number.isFinite(x) || !Number.isFinite(y)) return false;
    switch (element.localName) {
      case "rect":
      case "image": {
        const w = Number(element.getAttribute("width"));
        const h = Number(element.getAttribute("height"));
        if (!(w > 0 && h > 0)) return false;
        if (element.localName === "rect") ctx.fillRect(x, y, w, h);
        else {
          const src =
            element.getAttribute("href") ?? element.getAttribute("xlink:href");
          const image = src && frames?.get(src);
          if (!image) return false;
          // SVG's default image preserveAspectRatio is xMidYMid meet.
          const scale = Math.min(w / image.width, h / image.height);
          const dw = image.width * scale;
          const dh = image.height * scale;
          ctx.drawImage(image, x + (w - dw) / 2, y + (h - dh) / 2, dw, dh);
        }
        return true;
      }
      case "circle": {
        const cx = Number(element.getAttribute("cx"));
        const cy = Number(element.getAttribute("cy"));
        const radius = Number(element.getAttribute("r"));
        if (![cx, cy, radius].every(Number.isFinite) || radius < 0)
          return false;
        ctx.beginPath();
        ctx.arc(cx, cy, radius, 0, 2 * Math.PI);
        ctx.fill();
        return true;
      }
      case "path":
        ctx.fill(new Path2D(element.getAttribute("d") ?? ""));
        return true;
      case "text": {
        const family = element
          .getAttribute("font-family")
          ?.replace(/^'(.*)'$/, "$1");
        const weight = element.getAttribute("font-weight") ?? "normal";
        const size = Number(element.getAttribute("font-size"));
        if (
          !family ||
          !/^[\w -]+$/.test(family) ||
          /^(serif|sans-serif|monospace|cursive|fantasy|system-ui|ui-\w+|emoji|math|fangsong)$/i.test(
            family
          ) ||
          !(size > 0) ||
          !/^(normal|bold|[1-9]\d{0,2}|1000)$/.test(weight)
        )
          return false;
        const align = element.getAttribute("text-anchor");
        ctx.font = `${fontWeight(weight, family, fonts)} ${size}px ${JSON.stringify(family)}`;
        // Other modes draw heavier glyphs than SVG text. Missing in older TypeScript DOM types.
        Object.assign(ctx, { textRendering: "geometricPrecision" });
        ctx.textAlign =
          align === "middle" ? "center" : align === "end" ? "right" : "left";
        ctx.direction = "ltr";
        const text = (element.textContent ?? "")
          .replace(/[\t\n\r ]+/g, " ")
          .replace(/^ | $/g, "");
        ctx.fillText(text, x, y);
        return true;
      }
      default:
        return false;
    }
  } finally {
    ctx.restore();
  }
}

function paintChildren(
  ctx: CanvasRenderingContext2D,
  parent: Element,
  frames?: Map<string, HTMLCanvasElement>,
  fonts?: Fonts
): boolean {
  for (
    let node = parent.firstElementChild;
    node;
    node = node.nextElementSibling
  ) {
    if (
      !(node instanceof SVGGraphicsElement) ||
      !paint(ctx, node, frames, fonts)
    )
      return false;
  }
  return true;
}

/** Clear even when the project uses a translucent background. */
export function clearFrame(ctx: CanvasRenderingContext2D, color = "black") {
  const { width, height } = ctx.canvas;
  ctx.clearRect(0, 0, width, height);
  ctx.fillStyle = color;
  ctx.fillRect(0, 0, width, height);
}

export function paintCanvasFrame(
  ctx: CanvasRenderingContext2D,
  svg: SVGSVGElement,
  frames: Map<string, HTMLCanvasElement>,
  backgroundColor?: string,
  fonts?: Fonts
) {
  if (!supported(svg)) return false;
  const { x, y, width, height } = svg.viewBox.baseVal;
  if (width <= 0 || height <= 0) return false;
  const w = ctx.canvas.width;
  const h = ctx.canvas.height;
  const scale = Math.min(w / width, h / height);
  ctx.save();
  try {
    clearFrame(ctx, backgroundColor);
    ctx.translate((w - width * scale) / 2, (h - height * scale) / 2);
    ctx.scale(scale, scale);
    ctx.translate(-x, -y);
    return paintChildren(ctx, svg, frames, fonts);
  } finally {
    ctx.restore();
  }
}
