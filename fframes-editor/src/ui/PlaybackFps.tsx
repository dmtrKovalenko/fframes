import * as React from "react";

interface Props {
  frame: number;
  playing: boolean;
  fps: number;
}

/** Count distinct committed frames at paint time. A seek or skipped frame counts once. */
export function PlaybackFps({ frame, playing, fps }: Props) {
  const current = React.useRef(frame);
  const [rate, setRate] = React.useState<number | null>(null);
  React.useLayoutEffect(() => {
    current.current = frame;
  }, [frame]);

  React.useEffect(() => {
    if (!playing) {
      setRate(null);
      return;
    }
    let last = current.current;
    let since = performance.now();
    let shown = 0;
    let request: number;
    function measure(now: number) {
      if (last !== current.current) {
        last = current.current;
        shown++;
      }
      const elapsed = now - since;
      if (elapsed >= 1000) {
        setRate((shown * 1000) / elapsed);
        shown = 0;
        since = now;
      }
      request = requestAnimationFrame(measure);
    }
    function reset() {
      last = current.current;
      shown = 0;
      since = performance.now();
      setRate(null);
    }
    document.addEventListener("visibilitychange", reset);
    request = requestAnimationFrame(measure);
    return () => {
      cancelAnimationFrame(request);
      document.removeEventListener("visibilitychange", reset);
    };
  }, [playing]);

  const measured = playing && rate !== null;
  return (
    <span
      className="ff-fps tabular"
      title={
        measured
          ? "Displayed frames per second / project frame rate"
          : "Project frame rate"
      }
    >
      {measured && (
        <>
          <strong>{rate.toFixed(1)}</strong> /{" "}
        </>
      )}
      {fps} fps
    </span>
  );
}
