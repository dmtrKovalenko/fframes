import * as React from "react";
import { assets } from "../../services/FrameRenderer";
import { useStudio } from "../../Studio";
import type { AudioRange, TimelineRange } from "../../renderer";
import { useSize } from "../useSize";
import { Filmstrip } from "./Filmstrip";
import { clamp, ruler, visibleScenes } from "./time";

const colors = [
  "#94aeff",
  "#b79cff",
  "#f39cc9",
  "#f0c678",
  "#7dd3f1",
  "#9fd49a",
];

type Axis = { vertical: boolean; start: number; span: number };

function position(vertical: boolean, percent: number) {
  return vertical ? { top: percent + "%" } : { left: percent + "%" };
}

function bounds({ vertical, start, span }: Axis, range: TimelineRange) {
  const from = clamp((range.start - start) / span, 0, 1);
  const to = clamp((range.end - start) / span, 0, 1);
  if (to <= from) return null;
  const extent = (to - from) * 100 + "%";
  return {
    ...position(vertical, from * 100),
    ...(vertical ? { height: extent } : { width: extent }),
  };
}

function Waveform({
  clip,
  vertical,
  start,
  span,
}: Axis & { clip: AudioRange }) {
  const { controller, video } = useStudio();
  const [ref, { width, height }] = useSize<HTMLCanvasElement>();
  React.useEffect(() => {
    const buffer = assets(controller).audio.get(clip.name);
    const canvas = ref.current;
    if (!buffer || !canvas || !width || !height) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    canvas.width = Math.round(width * devicePixelRatio);
    canvas.height = Math.round(height * devicePixelRatio);
    const length = vertical ? canvas.height : canvas.width;
    const size = vertical ? canvas.width : canvas.height;
    const samplesPerFrame = ((clip.rate ?? 1) * buffer.sampleRate) / video.fps;
    const offset =
      (clip.offset ?? 0) * buffer.sampleRate +
      Math.max(0, start - clip.start) * samplesPerFrame;
    const visible =
      Math.min(start + span, clip.end) - Math.max(start, clip.start);
    const stride = (visible * samplesPerFrame) / length;
    const channels = Array.from({ length: buffer.numberOfChannels }, (_, i) =>
      buffer.getChannelData(i)
    );
    ctx.fillStyle = "#60bea5";
    for (let i = 0; i < length; i++) {
      const from = Math.floor(offset + stride * i);
      const to = Math.min(buffer.length, Math.ceil(offset + stride * (i + 1)));
      let peak = 0;
      // Bound the work for hours of audio in a narrow viewport.
      const step = Math.max(1, Math.floor(stride / 256));
      for (const samples of channels) {
        for (let j = from; j < to; j += step)
          peak = Math.max(peak, Math.abs(samples[j]));
      }
      const extent = clamp(peak * size, 1, size);
      const edge = (size - extent) / 2;
      if (vertical) ctx.fillRect(edge, i, extent, 1);
      else ctx.fillRect(i, edge, 1, extent);
    }
  }, [controller, video, clip, width, height, vertical, start, span]);
  return <canvas aria-hidden ref={ref} />;
}

export const Tracks = React.memo(function Tracks(
  props: Axis & {
    length: number;
    lanes: AudioRange[][];
    active: number;
    seek: (index: number) => void;
  }
) {
  const { vertical, start, span, length, active, lanes, seek } = props;
  const { video } = useStudio();
  const { fps, durationInFrames } = video;
  const scenes = visibleScenes(video);
  const { ticks, step } = ruler(
    durationInFrames,
    fps,
    (length * durationInFrames) / span
  );
  const axis = { start, span, vertical };
  const tickSpacing = (step * length) / span;
  const divisions = step < fps ? Math.min(10, step) : 10;
  return (
    <>
      <div
        className="ff-ruler"
        style={{
          backgroundSize: vertical
            ? "4px " + tickSpacing / divisions + "px"
            : tickSpacing / divisions + "px 4px",
          backgroundPosition: vertical
            ? "right " + (-start * length) / span + "px"
            : (-start * length) / span + "px bottom",
        }}
      >
        {ticks.map(tick => {
          const pixel = ((tick.frame - start) * length) / span;
          if (pixel < 0 || pixel > length + 0.5) return null;
          const labelSize = vertical ? 15 : tick.label.length * 7;
          const shift =
            clamp(pixel - labelSize / 2, 0, length - labelSize) - pixel;
          return (
            <span
              className="ff-tick"
              key={tick.frame}
              style={position(vertical, (pixel / length) * 100)}
            >
              <span
                style={{
                  transform: vertical
                    ? "translateY(" + shift + "px)"
                    : "translateX(" + shift + "px)",
                }}
              >
                {tick.label}
              </span>
            </span>
          );
        })}
      </div>
      {scenes.length > 0 && (
        <div className="ff-scenes">
          <span className="ff-gutter">Scenes</span>
          {scenes.map((scene, i) => {
            const style = bounds(axis, scene);
            if (!style) return null;
            const label = scene.name.split("::").pop() || "Scene " + (i + 1);
            const current = i === active;
            return (
              <button
                key={i}
                type="button"
                title={label}
                aria-label={label}
                onClick={() => seek(scene.start)}
                aria-current={current}
                className="ff-scene"
                style={{
                  ...style,
                  color: current
                    ? "var(--ff-orange)"
                    : colors[i % colors.length],
                }}
              >
                <span>{label}</span>
              </button>
            );
          })}
        </div>
      )}
      <div className="ff-strip">
        <span className="ff-gutter">V1</span>
        <Filmstrip {...axis} />
      </div>
      {lanes.length > 0 && (
        <div className="ff-audio">
          {lanes.map((clips, i) => (
            <div className="ff-lane" key={i}>
              <span className="ff-gutter">A{i + 1}</span>
              {clips.map((clip, j) => {
                const style = bounds(axis, clip);
                if (!style) return null;
                return (
                  <div
                    key={j}
                    style={style}
                    title={clip.name}
                    className="ff-clip"
                  >
                    <Waveform {...axis} clip={clip} />
                    {!vertical && <span>{clip.name}</span>}
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      )}
    </>
  );
});
