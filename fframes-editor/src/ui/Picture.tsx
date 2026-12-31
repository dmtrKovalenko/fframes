import * as React from "react";
import parse from "html-react-parser";
import { useStudio } from "../Studio";
import { assets } from "../services/FrameRenderer";

function scopeFamily(value: string, families: ReadonlyMap<string, string>) {
  return value.replace(
    /"[^"]*"|'[^']*'|[^,'"()]+/g,
    name =>
      families.get(
        name
          .trim()
          .replace(/^['"]|['"]$/g, "")
          .toLowerCase()
      ) ?? name
  );
}

function scopeStyle(
  style: CSSStyleDeclaration,
  families: ReadonlyMap<string, string>
) {
  // CSS variables may supply the family to a descendant's font declaration.
  for (const property of Array.from(style)) {
    if (property !== "font-family" && !property.startsWith("--")) continue;
    const value = style.getPropertyValue(property);
    const scoped = scopeFamily(value, families);
    if (value !== scoped)
      style.setProperty(property, scoped, style.getPropertyPriority(property));
  }
}

function scopeRules(rules: CSSRuleList, families: ReadonlyMap<string, string>) {
  for (const rule of Array.from(rules)) {
    if (rule instanceof CSSStyleRule) {
      if ("CSSScopeRule" in window && rule.selectorText.includes(":root"))
        rule.selectorText = rule.selectorText.replace(
          /:root(?![\w-])/g,
          ":scope"
        );
      scopeStyle(rule.style, families);
    }
    if ("cssRules" in rule) scopeRules(rule.cssRules as CSSRuleList, families);
  }
}

/** Scope fonts while parsing the preview, keeping the authored SVG intact for SDK hooks. */
export function usePicture(svg: string) {
  const { fontFamilies } = assets(useStudio().controller);
  const scope = React.useId();
  return React.useMemo(
    () =>
      parse(svg.trim(), {
        htmlparser2: { xmlMode: true },
        replace(node) {
          if (!("attribs" in node)) return;
          // Keep presentation attributes, inline styles and stylesheets at their
          // original precedence in the SVG cascade.
          const attrs = node.attribs;
          if ("transform-origin" in attrs) {
            attrs.transformOrigin = attrs["transform-origin"];
            delete attrs["transform-origin"];
          }
          if (node.name === "svg" && !node.parent)
            attrs["data-ff-picture"] = scope;
          if (!fontFamilies.size && node.name !== "style") return;
          // Leave the original attribute available to SVG selectors. A rule
          // with zero specificity gives the alias the same cascade priority.
          const family = attrs["font-family"];
          const scoped = family && scopeFamily(family, fontFamilies);
          if (
            scoped !== family ||
            (attrs.style && /font|--/i.test(attrs.style))
          ) {
            const { style } = document.createElement("span");
            style.cssText = attrs.style ?? "";
            scopeStyle(style, fontFamilies);
            if (scoped !== family && CSS.supports("font-family", scoped)) {
              attrs["data-ff-font"] = "";
              style.setProperty("--ff-family", scoped);
            }
            attrs.style = style.cssText;
          }
          if (node.name === "style") {
            const text = node.children[0];
            if (text?.type !== "text") return;
            const sheet = new CSSStyleSheet();
            sheet.replaceSync(text.data);
            scopeRules(sheet.cssRules, fontFamilies);
            const css = Array.from(sheet.cssRules, rule => rule.cssText).join(
              "\n"
            );
            // A stylesheet can be nested in <defs> and style its siblings.
            text.data =
              "CSSScopeRule" in window
                ? `@scope ([data-ff-picture="${scope}"]) { ${css} }`
                : css;
          }
        },
      }),
    [svg, fontFamilies, scope]
  );
}

interface Props {
  /** Changes only with the frame, unlike the styled children. */
  source: React.ReactNode;
  children: React.ReactNode;
  onError: (error: unknown) => void;
}

/** Keep the last good picture when the browser rejects a frame's markup. */
export class Picture extends React.Component<Props, { error?: unknown }> {
  state: { error?: unknown } = {};
  private good?: React.ReactNode;
  private tried?: React.ReactNode;
  private failed = false;

  static getDerivedStateFromError(error: unknown) {
    return { error };
  }

  componentDidCatch(error: unknown) {
    this.props.onError(error);
  }

  componentDidMount() {
    this.componentDidUpdate();
  }

  componentDidUpdate() {
    if (this.failed) return;
    this.good = this.props.children;
    if (this.state.error !== undefined) this.setState({ error: undefined });
  }

  render() {
    const { source, children } = this.props;
    // Try every frame once. React renders again after a failure.
    this.failed = this.state.error !== undefined && this.tried === source;
    this.tried = source;
    if (!this.failed) return children;
    // Without any picture the player cannot start.
    if (this.good === undefined) throw this.state.error;
    return this.good;
  }
}
