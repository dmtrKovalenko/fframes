import type { FontInfo } from "../renderer";

export type Fonts = ReadonlyMap<string, { info: FontInfo; face: FontFace }>;

// Canvas has no font-synthesis property and fakes bold when a family has no
// heavy face. Ask for the face that the player and the native renderer use.
function resolveFont(value: string, family: string, fonts: Fonts) {
  const weight =
    value === "bold" ? 700 : value === "normal" ? 400 : Number(value);
  const faces = Array.from(fonts.values()).filter(
    ({ info }) => info.name.toLowerCase() === family.toLowerCase()
  );
  if (!faces.length) return { weight, family };
  const upright = faces.filter(
    ({ info }) => info.style.toLowerCase() === "normal"
  );
  const usable = upright.length ? upright : faces;
  return {
    weight: Math.min(
      weight,
      Math.max(...usable.map(({ info }) => info.weight))
    ),
    family: usable[0].face.family,
  };
}

const common = ["id", "transform", "opacity", "clip-path"];
const paints = [
  "fill",
  "fill-opacity",
  "stroke",
  "stroke-opacity",
  "stroke-width",
  "stroke-linecap",
  "stroke-linejoin",
  "stroke-miterlimit",
  "paint-order",
];
const geometry: Record<string, string[]> = {
  rect: ["x", "y", "width", "height", "rx", "ry"],
  circle: ["cx", "cy", "r"],
  ellipse: ["cx", "cy", "rx", "ry"],
  path: ["d"],
};
// Everything else is rasterized by the browser as an SVG image.
const attributes = new Map(
  Object.entries<string[]>({
    svg: ["xmlns", "xmlns:xlink", "width", "height", "viewBox", "id"],
    g: common,
    text: [
      ...common,
      ...paints,
      "x",
      "y",
      "font-size",
      "font-family",
      "font-weight",
      "text-anchor",
      "xml:space",
    ],
    image: [
      ...common,
      "x",
      "y",
      "width",
      "height",
      "href",
      "xlink:href",
      "preserveAspectRatio",
    ],
    ...Object.fromEntries(
      Object.entries(geometry).map(([name, own]) => [
        name,
        [...common, ...paints, ...own],
      ])
    ),
  }).map(([name, allowed]) => [name, new Set<string>(allowed)] as const)
);

/** Elements that draw nothing where they stand. */
export const definitions =
  "defs, linearGradient, radialGradient, clipPath, mask, filter, pattern, symbol, marker";

function isColor(value: string) {
  return (
    /^(#[0-9a-f]{3,8}|[a-z]+|rgba?\([\d.,% /]+\))$/i.test(value) &&
    !/^(currentcolor|inherit|unset|initial|revert)$/i.test(value) &&
    CSS.supports("color", value)
  );
}

/** Draws the common part of SVG on a canvas, with the pixels of the browser's SVG. */
export class CanvasPainter {
  /** What the last failed check() could not draw. */
  reason = "";
  private dry = false;
  private depth = 0;
  private readonly layers: CanvasRenderingContext2D[] = [];

  constructor(
    private readonly frames: ReadonlyMap<string, HTMLCanvasElement>,
    private readonly fonts: Fonts
  ) {}

  /** Whether paint() can draw the element. Nothing is drawn. */
  check(ctx: CanvasRenderingContext2D, element: Element) {
    this.dry = true;
    this.reason = "";
    try {
      return this.paint(ctx, element);
    } finally {
      this.dry = false;
    }
  }

  /** A group that only moves its children. */
  isPlainGroup(element: Element): element is SVGGElement {
    return (
      element.localName === "g" &&
      this.supported(element) &&
      !element.hasAttribute("opacity") &&
      !element.hasAttribute("clip-path")
    );
  }

  transform(ctx: CanvasRenderingContext2D, element: SVGGraphicsElement) {
    const list = element.transform.baseVal;
    for (let i = 0; i < list.numberOfItems; i++) {
      const { a, b, c, d, e, f } = list.getItem(i).matrix;
      ctx.transform(a, b, c, d, e, f);
    }
  }

  private fail(element: Element, name?: string): false {
    this.reason ||= `<${element.localName}${name ? ` ${name}="${element.getAttribute(name)}"` : ""}>`;
    return false;
  }

  supported(element: Element) {
    const allowed = attributes.get(element.localName);
    if (!allowed) return this.fail(element);
    const other = element.getAttributeNames().find(name => !allowed.has(name));
    return other ? this.fail(element, other) : true;
  }

  paint(ctx: CanvasRenderingContext2D, element: Element): boolean {
    if (
      element.matches(definitions) ||
      /^(title|desc)$/.test(element.localName)
    )
      return true;
    if (!(element instanceof SVGGraphicsElement)) return this.fail(element);
    if (!this.supported(element)) return false;
    const group = element.localName === "g";
    if (!group && element.childElementCount) return this.fail(element);
    const opacity = Number(element.getAttribute("opacity") ?? 1);
    if (!Number.isFinite(opacity)) return this.fail(element, "opacity");
    ctx.save();
    try {
      this.transform(ctx, element);
      if (element.hasAttribute("clip-path") && !this.clip(ctx, element))
        return this.fail(element, "clip-path");
      ctx.globalAlpha *= Math.max(0, Math.min(1, opacity));
      const stroke = element.getAttribute("stroke") ?? "none";
      const overlaps = group
        ? element.childElementCount > 1
        : stroke !== "none" && element.getAttribute("fill") !== "none";
      const draw = (target: CanvasRenderingContext2D) =>
        group ? this.children(target, element) : this.leaf(target, element);
      // Parts that overlap must not shine through each other.
      return ctx.globalAlpha < 1 && overlaps && !this.dry
        ? this.layer(ctx, draw)
        : draw(ctx);
    } finally {
      ctx.restore();
    }
  }

  private children(ctx: CanvasRenderingContext2D, parent: Element) {
    for (const child of Array.from(parent.children))
      if (!this.paint(ctx, child)) return false;
    return true;
  }

  private layer(
    ctx: CanvasRenderingContext2D,
    draw: (ctx: CanvasRenderingContext2D) => boolean
  ) {
    const { width, height } = ctx.canvas;
    let layer = this.layers[this.depth];
    if (!layer) {
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
      layer = this.layers[this.depth] = canvas.getContext("2d")!;
    }
    layer.clearRect(0, 0, width, height);
    layer.save();
    this.depth++;
    try {
      layer.setTransform(ctx.getTransform());
      if (!draw(layer)) return false;
    } finally {
      this.depth--;
      layer.restore();
    }
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.drawImage(layer.canvas, 0, 0);
    return true;
  }

  private clip(ctx: CanvasRenderingContext2D, element: SVGGraphicsElement) {
    const id = /^url\(["']?#([\w-]+)["']?\)$/.exec(
      element.getAttribute("clip-path")!
    )?.[1];
    const clip = id && element.ownerSVGElement?.getElementById(id);
    if (
      !clip ||
      clip.localName !== "clipPath" ||
      // SVG unions the children. A compound canvas path can cancel overlaps.
      clip.childElementCount !== 1 ||
      clip.getAttributeNames().some(name => name !== "id")
    )
      return false;
    const shape = clip.firstElementChild!;
    const own = geometry[shape.localName];
    if (!Array.isArray(own)) return false;
    const allowed = ["id", "fill", ...own];
    if (shape.getAttributeNames().some(n => !allowed.includes(n))) return false;
    const path = this.outline(shape);
    if (!path) return false;
    ctx.clip(path);
    return true;
  }

  private outline(element: Element) {
    const number = (name: string) => Number(element.getAttribute(name));
    const path = new Path2D();
    switch (element.localName) {
      case "path":
        return new Path2D(element.getAttribute("d") ?? "");
      case "rect": {
        const [x, y, w, h] = ["x", "y", "width", "height"].map(number);
        const rx = Number(
          element.getAttribute("rx") ?? element.getAttribute("ry")
        );
        const ry = Number(
          element.getAttribute("ry") ?? element.getAttribute("rx")
        );
        if (![x, y, rx, ry].every(Number.isFinite) || !(w > 0 && h > 0))
          return null;
        if (!(rx > 0 && ry > 0)) path.rect(x, y, w, h);
        else if (!path.roundRect) return null;
        else
          path.roundRect(x, y, w, h, {
            x: Math.min(rx, w / 2),
            y: Math.min(ry, h / 2),
          });
        return path;
      }
      default: {
        const circle = element.localName === "circle";
        const [cx, cy] = ["cx", "cy"].map(number);
        const rx = number(circle ? "r" : "rx");
        const ry = number(circle ? "r" : "ry");
        // A missing radius of an ellipse is "auto", not 0.
        if (![cx, cy, rx, ry].every(Number.isFinite) || rx < 0 || ry < 0)
          return null;
        if (!circle && !(rx && ry)) return null;
        if (rx) path.ellipse(cx, cy, rx, ry, 0, 0, 2 * Math.PI);
        return path;
      }
    }
  }

  private leaf(ctx: CanvasRenderingContext2D, element: Element): boolean {
    if (element.localName === "image") return this.image(ctx, element);
    let fill: () => void;
    let stroke: () => void;
    if (element.localName === "text") {
      const x = Number(element.getAttribute("x"));
      const y = Number(element.getAttribute("y"));
      if (!Number.isFinite(x) || !Number.isFinite(y))
        return this.fail(element, Number.isFinite(x) ? "y" : "x");
      if (!this.font(ctx, element)) return false;
      const content = element.textContent ?? "";
      const text =
        element.getAttribute("xml:space") === "preserve"
          ? content.replace(/\r\n|[\t\n\r]/g, " ")
          : content.replace(/[\t\n\r ]+/g, " ").replace(/^ | $/g, "");
      fill = () => ctx.fillText(text, x, y);
      stroke = () => ctx.strokeText(text, x, y);
    } else {
      const outline = this.outline(element);
      if (!outline) return this.fail(element);
      fill = () => ctx.fill(outline);
      stroke = () => ctx.stroke(outline);
    }

    const steps: [string, string, () => void][] = [
      ["fill", element.getAttribute("fill") ?? "black", fill],
      ["stroke", element.getAttribute("stroke") ?? "none", stroke],
    ];
    const order = element.getAttribute("paint-order") ?? "normal";
    if (/^stroke( fill)?( markers)?$/.test(order)) steps.reverse();
    else if (!/^(normal|fill( stroke)?( markers)?)$/.test(order))
      return this.fail(element, "paint-order");

    const width = Number(element.getAttribute("stroke-width") ?? 1);
    const miter = Number(element.getAttribute("stroke-miterlimit") ?? 4);
    const join = element.getAttribute("stroke-linejoin") ?? "miter";
    const cap = element.getAttribute("stroke-linecap") ?? "butt";
    if (!(width >= 0)) return this.fail(element, "stroke-width");
    if (!(miter >= 1)) return this.fail(element, "stroke-miterlimit");
    if (!/^(miter|round|bevel)$/.test(join))
      return this.fail(element, "stroke-linejoin");
    if (!/^(butt|round|square)$/.test(cap))
      return this.fail(element, "stroke-linecap");
    ctx.miterLimit = miter;
    ctx.lineJoin = join as CanvasLineJoin;
    ctx.lineCap = cap as CanvasLineCap;
    if (width) ctx.lineWidth = width;

    const alpha = ctx.globalAlpha;
    for (const [name, color, draw] of steps) {
      if (color === "none" || (name === "stroke" && !width)) continue;
      if (!isColor(color)) return this.fail(element, name);
      const opacity = Number(element.getAttribute(name + "-opacity") ?? 1);
      if (!Number.isFinite(opacity))
        return this.fail(element, name + "-opacity");
      if (this.dry) continue;
      ctx.globalAlpha = alpha * Math.max(0, Math.min(1, opacity));
      if (name === "fill") ctx.fillStyle = color;
      else ctx.strokeStyle = color;
      draw();
    }
    return true;
  }

  private font(ctx: CanvasRenderingContext2D, element: Element) {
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
      )
    )
      return this.fail(element, "font-family");
    if (!(size > 0)) return this.fail(element, "font-size");
    if (!/^(normal|bold|[1-9]\d{0,2}|1000)$/.test(weight))
      return this.fail(element, "font-weight");
    const align = element.getAttribute("text-anchor");
    const font = resolveFont(weight, family, this.fonts);
    ctx.font = `${font.weight} ${size}px ${JSON.stringify(font.family)}`;
    // Other modes draw heavier glyphs than SVG text. Missing in older TypeScript DOM types.
    Object.assign(ctx, { textRendering: "geometricPrecision" });
    ctx.textAlign =
      align === "middle" ? "center" : align === "end" ? "right" : "left";
    ctx.direction = "ltr";
    return true;
  }

  private image(ctx: CanvasRenderingContext2D, element: Element) {
    const [x, y, w, h] = ["x", "y", "width", "height"].map(name =>
      Number(element.getAttribute(name))
    );
    const image = this.frames.get(
      element.getAttribute("href") ?? element.getAttribute("xlink:href") ?? ""
    );
    const fit =
      /^(?:none|x(Min|Mid|Max)Y(Min|Mid|Max)(?: +(meet|slice))?)$/.exec(
        element.getAttribute("preserveAspectRatio") ?? "xMidYMid"
      );
    if (!fit) return this.fail(element, "preserveAspectRatio");
    if (!image || ![x, y].every(Number.isFinite) || !(w > 0 && h > 0))
      return this.fail(element);
    if (this.dry) return true;
    const [, alignX, alignY, mode] = fit;
    if (!alignX) {
      ctx.drawImage(image, x, y, w, h);
      return true;
    }
    const scale = (mode === "slice" ? Math.max : Math.min)(
      w / image.width,
      h / image.height
    );
    const dw = image.width * scale;
    const dh = image.height * scale;
    const at = { Min: 0, Mid: 0.5, Max: 1 } as Record<string, number>;
    if (mode === "slice") {
      ctx.beginPath();
      ctx.rect(x, y, w, h);
      ctx.clip();
    }
    ctx.drawImage(
      image,
      x + (w - dw) * at[alignX],
      y + (h - dh) * at[alignY],
      dw,
      dh
    );
    return true;
  }
}

/** Clear even when the project uses a translucent background. */
export function clearFrame(ctx: CanvasRenderingContext2D, color = "black") {
  const { width, height } = ctx.canvas;
  ctx.clearRect(0, 0, width, height);
  ctx.fillStyle = color;
  ctx.fillRect(0, 0, width, height);
}

/** Map the viewBox to the canvas like the default preserveAspectRatio. */
export function applyViewBox(
  ctx: CanvasRenderingContext2D,
  { x, y, width, height }: DOMRect
) {
  const w = ctx.canvas.width;
  const h = ctx.canvas.height;
  const scale = Math.min(w / width, h / height);
  ctx.translate((w - width * scale) / 2, (h - height * scale) / 2);
  ctx.scale(scale, scale);
  ctx.translate(-x, -y);
}
