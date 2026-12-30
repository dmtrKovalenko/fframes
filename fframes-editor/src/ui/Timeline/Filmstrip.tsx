import * as React from "react";
import { useStudio } from "../../Studio";
import { createRasterizer } from "../../services/FrameRenderer";
import { useSize } from "../useSize";

interface StripProps {
  vertical: boolean;
  start: number;
  span: number;
}

export const Filmstrip = React.memo(function Filmstrip({
  vertical,
  start,
  span,
}: StripProps) {
  const { video, controller, thumbnail, refreshFilmstrip } = useStudio();
  const [canvas, { width, height }] = useSize<HTMLCanvasElement>();
  const [revision, invalidate] = React.useReducer(n => n + 1, 0);
  React.useLayoutEffect(() => {
    refreshFilmstrip.current = invalidate;
    return () => {
      refreshFilmstrip.current = null;
    };
  }, [refreshFilmstrip]);

  React.useEffect(() => {
    const target = canvas.current;
    if (!target || !width || !height) return;
    const ctx = target.getContext("2d");
    if (!ctx) return;
    const job = new AbortController();
    const scale = Math.min(2, devicePixelRatio);
    const w = Math.round(width * scale);
    const h = Math.round(height * scale);
    const aspect = video.width / video.height;
    const count = Math.min(
      80,
      Math.max(1, Math.round(vertical ? (h / w) * aspect : w / h / aspect))
    );
    const tile = document.createElement("canvas");
    // Decode at the source aspect ratio, then crop each cell to fill its bounds.
    tile.width = Math.max(1, vertical ? w : Math.round(h * aspect));
    tile.height = Math.max(1, vertical ? Math.round(w / aspect) : h);
    const dest = tile.getContext("2d");
    if (!dest) return;
    const rasterizer = createRasterizer(controller, video, dest, thumbnail);

    async function paint() {
      for (let i = 0; i < count; i++) {
        job.signal.throwIfAborted();
        const frame = Math.floor(start + ((i + 0.5) * span) / count);
        await rasterizer.draw(
          Math.min(video.durationInFrames - 1, frame),
          job.signal
        );
        if (job.signal.aborted || !target || !ctx) return;
        if (target.width !== w || target.height !== h) {
          target.width = w;
          target.height = h;
        }
        const from = Math.round((i * (vertical ? h : w)) / count);
        const to = Math.round(((i + 1) * (vertical ? h : w)) / count);
        const cw = vertical ? w : to - from;
        const ch = vertical ? to - from : h;
        const ratio = Math.max(cw / tile.width, ch / tile.height);
        const sw = cw / ratio;
        const sh = ch / ratio;
        const x = vertical ? 0 : from;
        const y = vertical ? from : 0;
        ctx.clearRect(x, y, cw, ch);
        ctx.drawImage(
          tile,
          (tile.width - sw) / 2,
          (tile.height - sh) / 2,
          sw,
          sh,
          x,
          y,
          cw,
          ch
        );
        // Give playback and input a turn for complex, CPU-rendered scenes.
        if (i % 3 === 2)
          await new Promise(resolve => requestAnimationFrame(resolve));
      }
    }
    const timer = window.setTimeout(() => {
      paint()
        .catch(error => {
          if (!job.signal.aborted)
            console.warn("Unable to draw the timeline", error);
        })
        .finally(rasterizer.dispose);
    }, 45);
    return () => {
      clearTimeout(timer);
      job.abort();
    };
  }, [
    video,
    controller,
    thumbnail,
    vertical,
    start,
    span,
    width,
    height,
    revision,
  ]);
  return (
    <canvas ref={canvas} aria-label="Video thumbnails" className="ff-film" />
  );
});
