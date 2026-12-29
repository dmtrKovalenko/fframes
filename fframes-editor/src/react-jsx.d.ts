// genType emits JSX.Element with the pre-React 19 global namespace.
declare namespace JSX {
  type Element = import("react").ReactElement;
}

// The editor's esbuild SVG loader returns just the base64 payload.
declare module "*.svg" {
  const base64: string;
  export default base64;
}
