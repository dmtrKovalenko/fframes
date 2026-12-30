import * as React from "react";
import { useStudio, type Playback } from "../../Studio";
import type { AudioRange } from "../../renderer";
import { useSize } from "../useSize";
import { clamp, clock, visibleScenes } from "./time";
import { Tracks } from "./Tracks";

interface TimelineProps extends Playback {
  lanes: AudioRange[][];
  vertical: boolean;
  magnet?: number;
  zoom: number;
  setZoom: (scale: number) => void;
}

export function Timeline({
  frame,
  playing,
  play,
  pause,
  seek,
  vertical,
  lanes,
  magnet,
  zoom,
  setZoom,
}: TimelineProps) {
  const { video } = useStudio();
  const { durationInFrames: count, fps } = video;
  const [ref, size] = useSize<HTMLDivElement>();
  const length = vertical ? size.height : size.width;
  const span = count / zoom;
  const [offset, setOffset] = React.useState(() =>
    clamp(frame - span / 2, 0, count - span)
  );
  const start = clamp(offset, 0, count - span);
  const [hover, setHover] = React.useState<number | null>(null);
  const drag = React.useRef<{ pointer: number; resume: boolean } | null>(null);
  const anchor = React.useRef<number | null>(null);
  const previous = React.useRef({ span, frame });
  const jump = React.useCallback(
    (target: number) => {
      if (Number.isFinite(target))
        seek(clamp(Math.round(target), 0, count - 1));
    },
    [seek, count]
  );

  React.useLayoutEffect(() => {
    const prev = previous.current;
    if (prev.span !== span) {
      // Keep the cursor (wheel) or playhead (keyboard/buttons) at its old pixel.
      const point = anchor.current ?? frame;
      const fraction = clamp((point - offset) / prev.span, 0, 1);
      setOffset(clamp(point - fraction * span, 0, count - span));
      anchor.current = null;
    } else if (
      frame !== prev.frame &&
      (frame < start || frame >= start + span)
    ) {
      setOffset(clamp(frame - (playing ? 0 : span / 2), 0, count - span));
    }
    previous.current = { span, frame };
  }, [frame, playing, count, offset, start, span]);

  function at(x: number, y: number) {
    const rect = ref.current!.getBoundingClientRect();
    const pixel = vertical ? y - rect.top : x - rect.left;
    return clamp(
      Math.round(start + span * clamp(pixel / length, 0, 1)),
      0,
      count - 1
    );
  }

  React.useEffect(() => {
    const target = ref.current;
    if (!target) return;
    function wheel(event: WheelEvent) {
      if (event.ctrlKey || event.metaKey) {
        event.preventDefault();
        const next = clamp(zoom * Math.exp(-event.deltaY * 0.01), 1, 16);
        if (zoom !== next) {
          setHover(null);
          anchor.current = at(event.clientX, event.clientY);
          setZoom(next);
        }
      } else if (zoom > 1 && (event.deltaX || event.shiftKey)) {
        event.preventDefault();
        setHover(null);
        setOffset(
          clamp(
            start + ((event.deltaX || event.deltaY) * span) / length,
            0,
            count - span
          )
        );
      }
    }
    target.addEventListener("wheel", wheel, { passive: false });
    return () => target.removeEventListener("wheel", wheel);
  }, [count, length, zoom, vertical, span, start, setZoom]);

  function finish(e: React.PointerEvent) {
    if (drag.current?.pointer !== e.pointerId) return;
    const { resume } = drag.current;
    drag.current = null;
    setHover(null);
    if (resume) play();
  }

  function point(n: number) {
    const pos = (100 * (n - start)) / span + "%";
    return vertical ? { top: pos } : { left: pos };
  }
  const visible = (n: number) => n >= start && n <= start + span;
  const scenes = visibleScenes(video);
  const active = scenes.findIndex(s => s.start <= frame && frame < s.end);

  return (
    <section className="ff-timeline" aria-label="Timeline">
      <div
        ref={ref}
        className="ff-tracks"
        data-scenes={scenes.length > 0}
        onPointerDown={e => {
          if (
            e.button !== 0 ||
            !e.isPrimary ||
            (e.target as Element).closest("button")
          )
            return;
          e.currentTarget.setPointerCapture(e.pointerId);
          drag.current = { pointer: e.pointerId, resume: playing };
          if (playing) pause();
          const dest = at(e.clientX, e.clientY);
          jump(dest);
          setHover(dest);
        }}
        onPointerMove={e => {
          const dest = at(e.clientX, e.clientY);
          if (drag.current?.pointer === e.pointerId) jump(dest);
          setHover(dest);
        }}
        onPointerUp={finish}
        onPointerCancel={finish}
        onLostPointerCapture={finish}
        onPointerLeave={() => setHover(null)}
      >
        <div
          role="slider"
          tabIndex={0}
          aria-label="Playhead"
          aria-valuemin={0}
          aria-valuemax={count - 1}
          aria-valuenow={frame}
          aria-valuetext={clock(frame, fps) + ", frame " + frame}
          aria-orientation={vertical ? "vertical" : "horizontal"}
          onKeyDown={event => {
            if (
              ![
                "ArrowLeft",
                "ArrowRight",
                "ArrowUp",
                "ArrowDown",
                "Home",
                "End",
              ].includes(event.key)
            )
              return;
            event.stopPropagation();
            event.preventDefault();
            pause();
            if (event.key === "Home") jump(0);
            else if (event.key === "End") jump(count - 1);
            else
              jump(
                frame +
                  (event.key === "ArrowRight" || event.key === "ArrowUp"
                    ? 1
                    : -1)
              );
          }}
          className="ff-scrub"
        />
        {length > 0 && (
          <Tracks
            {...{ vertical, length, start, span, active, lanes }}
            seek={jump}
          />
        )}
        {magnet !== undefined && visible(magnet) && (
          <button
            type="button"
            className="ff-marker ff-magnet"
            style={point(magnet)}
            title={"Pinned frame " + magnet}
            onClick={() => jump(magnet)}
          />
        )}
        {hover !== null && (
          <div className="ff-hover" style={point(hover)}>
            <span
              style={{
                transform: vertical
                  ? "translateY(-50%)"
                  : "translateX(" +
                    clamp((-100 * (hover - start)) / span, -95, -5) +
                    "%)",
              }}
            >
              {clock(hover, fps)} ({hover}f)
            </span>
          </div>
        )}
        {visible(frame) && <div className="ff-playhead" style={point(frame)} />}
      </div>
    </section>
  );
}
