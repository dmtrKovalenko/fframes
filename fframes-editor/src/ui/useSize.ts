import * as React from "react";

/** Use the host's content box so embedded editors also respond to panel resizing. */
export function useSize<T extends HTMLElement>() {
  const ref = React.useRef<T>(null);
  const [size, set] = React.useState({ width: 0, height: 0 });
  React.useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    function measure() {
      if (!element) return;
      const width = element.clientWidth;
      const height = element.clientHeight;
      set(prev =>
        prev.width === width && prev.height === height
          ? prev
          : { width, height }
      );
    }
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return [ref, size] as const;
}
