import * as React from "react";
import {
  ChevronDown,
  PauseSm,
  PlayTriangle,
  X,
} from "@openai/apps-sdk-ui/components/Icon";
import {
  playbackRate,
  useStudio,
  volumePercent,
  type Playback,
} from "../Studio";
import { Dock } from "./Dock.gen";
import { Timeline } from "./Timeline/Timeline";
import { clamp, packAudio, visibleScenes } from "./Timeline/time";
import { ProjectPanel } from "./ProjectPanel";
import { PlaybackTools } from "./PlaybackTools";
import { useSize } from "./useSize";
import type { VideoMeta } from "../renderer";
import { Picture } from "./Picture";

interface Props extends Playback {
  theme: string;
  children: React.ReactNode;
  media: React.ReactNode;
  magnet?: number;
  volume?: number;
  looping: boolean;
  pin: () => void;
}

const shortcuts = [
  ["Play / pause", "Space"],
  ["Jump backward / forward", "←", "→"],
  ["Previous / next frame", "↓", "↑"],
  ["Previous / next scene", "[", "]"],
  ["First / last frame", "Home", "End"],
  ["Jump in 10% steps", "0 to 9"],
  ["Pin frame / go to pin", "M", "Shift+J"],
  ["Loop", "R"],
  ["Timeline zoom", "−", "+"],
  ["Toggle timeline", "T"],
  ["Toggle project panel", "E", "⌘B"],
  ["Fullscreen", "F"],
  ["Keyboard shortcuts", "?"],
];

// Same panel sizing as the native studio. Only grow automatically into letterboxing.
function layout(
  width: number,
  height: number,
  aspect: number,
  audio: number,
  hasScenes: boolean,
  custom?: number
) {
  const rows = Math.min(audio, height >= 600 ? 3 : height >= 340 ? 1 : 0);
  const chrome = 104 + (hasScenes ? 30 : 0);
  const base =
    chrome + (height >= 480 ? 58 : height >= 340 ? 36 : 0) + 36 * rows;
  const limit =
    chrome +
    clamp((width - 74) / (4 * aspect), 58, 180) * (1 + (rows * 36) / 58);
  const auto = Math.max(
    base,
    Math.min(height - width / aspect, limit, height * 0.4)
  );
  const min = chrome + (height >= 340 ? 30 + rows * 24 : 0);
  const max = Math.max(min, Math.min(height * 0.6, height - (240 - chrome)));
  const panel = Math.round(clamp(custom ?? auto, min, max));
  const lane = Math.max(
    24,
    Math.round(((panel - chrome) * 36) / (58 + rows * 36))
  );
  const vertical = aspect < 1 && width >= 660 && height >= 340;
  const sidebar = clamp(width - height * aspect, 320, 416);
  return { panel, min, max, lane, rows, sidebar, vertical };
}

/** Validate host input and expose the transport to the player handle. */
function useTransport(props: Props): Playback {
  const { playback } = useStudio();
  const { frame, playing, seek, play, pause, setLoop, setMuted } = props;
  const transport: Playback = {
    frame,
    playing,
    seek,
    play,
    pause,
    setLoop,
    setMuted,
    setVolume: value => props.setVolume(volumePercent(value)),
    setPlaybackRate: value => props.setPlaybackRate(playbackRate(value)),
  };
  React.useLayoutEffect(() => {
    playback.current = transport;
    return () => {
      playback.current = null;
    };
  });
  return transport;
}

/** Contain the frame in the surrounding .ff-preview size container. */
function fitPicture(children: React.ReactNode, video: VideoMeta) {
  if (!React.isValidElement<React.SVGProps<SVGSVGElement>>(children))
    return children;
  const ratio = video.width / video.height;
  return React.cloneElement(children, {
    viewBox: children.props.viewBox || `0 0 ${video.width} ${video.height}`,
    style: {
      backgroundColor: video.backgroundColor ?? "black",
      ...children.props.style,
      width: `min(100%, ${100 * ratio}cqh)`,
      height: `min(100%, ${100 / ratio}cqw)`,
    },
  });
}

/** The picture alone. The host draws its own controls around it. */
function PictureView(props: Props) {
  const { video, onError } = useStudio();
  const { pause } = useTransport(props);
  return (
    <div
      className="ff-preview"
      style={{ width: "100%", height: "100%", cursor: "auto" }}
    >
      <Picture
        source={props.children}
        onError={error => {
          pause();
          onError(error);
        }}
      >
        {fitPicture(props.children, video)}
      </Picture>
    </div>
  );
}

export function StudioView(props: Props) {
  return useStudio().ui === "none" ? (
    <PictureView {...props} />
  ) : (
    <FullStudio {...props} />
  );
}

function FullStudio(props: Props) {
  const studio = useStudio();
  const { options, video } = studio;
  const scenes = visibleScenes(video);
  const {
    children,
    media,
    playing,
    frame,
    seek,
    play,
    pause,
    looping,
    setLoop,
    setMuted,
    pin,
    magnet,
    volume,
    setVolume,
  } = props;
  const { durationInFrames: count, fps } = video;
  const root = React.useRef<HTMLDivElement>(null);
  const heading = React.useId();
  const [viewport, { width, height }] = useSize<HTMLDivElement>();
  const [expanded, setExpanded] = React.useState(studio.showPanel);
  const [fullscreen, setFullscreen] = React.useState(false);
  const [timeline, setTimeline] = React.useState(!options.hideDock);
  const [customHeight, resize] = React.useState<number>();
  const [zoom, setScale] = React.useState(1);
  const setZoom = React.useCallback(
    (scale: number) => setScale(clamp(scale, 1, 16)),
    []
  );
  const [flash, setFlash] = React.useState<"play" | "pause" | null>(null);
  const modal = React.useRef<HTMLDialogElement>(null);
  const lanes = React.useMemo(() => packAudio(video.audioMap ?? []), [video]);
  const { panel, min, max, lane, rows, sidebar, vertical } = layout(
    width,
    height,
    video.width / video.height,
    lanes.length,
    scenes.length > 0,
    customHeight
  );
  const visible = timeline && height >= 218;
  const transport = useTransport(props);

  React.useEffect(() => {
    function sync() {
      setFullscreen(isFullscreen());
    }
    document.addEventListener("fullscreenchange", sync);
    return () => document.removeEventListener("fullscreenchange", sync);
  }, []);
  React.useEffect(() => {
    if (flash === null) return;
    const timer = setTimeout(() => setFlash(null), 360);
    return () => clearTimeout(timer);
  }, [flash]);

  function isFullscreen() {
    const scope = studio.mount.getRootNode();
    return (
      (scope instanceof ShadowRoot ? scope : document).fullscreenElement ===
      studio.mount
    );
  }
  function toggleFullscreen() {
    if (isFullscreen()) {
      void document.exitFullscreen();
    } else if (fullscreen) {
      setFullscreen(false);
    } else if (document.fullscreenEnabled && studio.mount.requestFullscreen) {
      void studio.mount.requestFullscreen().catch(() => setFullscreen(true));
    } else {
      setFullscreen(true);
    }
  }
  function step(direction: number) {
    pause();
    seek(frame + direction);
  }
  function jump(direction: number) {
    seek(frame + direction * fps * options.rewindStepInSeconds);
  }
  function togglePlayback() {
    if (playing) pause();
    else play();
  }
  function toggleProject() {
    if (fullscreen) return;
    if (expanded) root.current?.focus({ preventScroll: true });
    setExpanded(was => !was);
  }
  function toggleTimeline() {
    setTimeline(was => !was);
  }
  function showShortcuts() {
    modal.current?.showModal();
  }
  React.useEffect(() => {
    function keydown(e: KeyboardEvent) {
      if (e.defaultPrevented || e.isComposing || e.altKey || e.ctrlKey) return;
      const path = e.composedPath();
      const target = path[0];
      const player = path.find(
        node => node instanceof Element && node.classList.contains("ff-studio")
      );
      if ((studio.embedded || player) && player !== root.current) return;
      if (modal.current?.open) return;
      if (e.key === "Escape" && !e.metaKey) {
        if (root.current?.querySelector(":popover-open")) return;
        if (fullscreen) toggleFullscreen();
        else if (expanded) toggleProject();
        else if (!timeline) setTimeline(true);
        return;
      }
      if (
        target instanceof Element &&
        target.closest(
          "textarea, input, select, [contenteditable], [role=textbox], [role=slider]"
        )
      )
        return;
      if (e.metaKey) {
        if (fullscreen || e.shiftKey || e.key.toLowerCase() !== "b") return;
        e.preventDefault();
        if (!e.repeat) toggleProject();
        return;
      }
      if (target instanceof Element && target.closest(".ff-project")) return;
      if (
        e.key === " " &&
        target instanceof Element &&
        target.closest("button, a")
      )
        return;
      if (
        e.repeat &&
        ![
          "ArrowRight",
          "ArrowLeft",
          "ArrowUp",
          "ArrowDown",
          "h",
          "j",
          "k",
          "l",
          ",",
          ".",
        ].includes(e.key)
      )
        return;
      switch (e.key) {
        case " ":
          togglePlayback();
          break;
        case "Home":
        case "g":
          seek(0);
          break;
        case "End":
        case "G":
          seek(count - 1);
          break;
        case "ArrowLeft":
        case "h":
          if (e.shiftKey) seek(0);
          else jump(-1);
          break;
        case "ArrowRight":
        case "l":
          if (e.shiftKey) seek(count - 1);
          else jump(1);
          break;
        case "ArrowDown":
        case ",":
          step(-1);
          break;
        case "j":
          if (e.shiftKey) seek(magnet ?? 0);
          else step(-1);
          break;
        case "ArrowUp":
        case "k":
        case ".":
          step(1);
          break;
        case "J":
          seek(magnet ?? 0);
          break;
        case "m":
          pin();
          break;
        case "r":
          setLoop(!looping);
          break;
        case "t":
          toggleTimeline();
          break;
        case "f":
          toggleFullscreen();
          break;
        case "e":
          toggleProject();
          break;
        case "?":
          showShortcuts();
          break;
        case "[":
        case "]": {
          if (!scenes.length) return;
          const starts = scenes.map(scene => scene.start);
          if (e.key === "[") seek(starts.reverse().find(f => f < frame) ?? 0);
          else seek(starts.find(f => f > frame) ?? count - 1);
          break;
        }
        case "=":
        case "+":
          setZoom(zoom * 2);
          break;
        case "-":
          setZoom(zoom / 2);
          break;
        case "v":
          if (volume !== undefined) setMuted(volume > 0);
          break;
        case "V":
          if (volume !== undefined)
            setVolume(volume + options.volumeStepFrom0To100);
          break;
        default:
          if (!/^[0-9]$/.test(e.key)) return;
          seek(Math.floor((count * Number(e.key)) / 10));
      }
      e.preventDefault();
    }
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  });

  return (
    <div
      id={studio.embedded ? undefined : "fframes-editor"}
      ref={root}
      tabIndex={-1}
      className="ff-studio relative flex flex-col overflow-hidden font-sans antialiased"
      data-theme={props.theme}
      data-fullscreen={fullscreen}
      data-embedded={studio.embedded}
      onMouseDown={event => {
        const button = (event.target as Element).closest("button");
        if (button && !button.closest(".ff-project, [role=dialog]")) {
          // Pointer interactions return shortcuts to the player. Tab retains normal button behavior.
          event.preventDefault();
          root.current?.focus({ preventScroll: true });
        }
      }}
    >
      <div className="ff-shell">
        <ProjectPanel
          expanded={expanded && !fullscreen}
          toggle={toggleProject}
          media={media}
          transport={transport}
        />
        <div
          className="ff-workspace"
          ref={viewport}
          data-vertical={vertical}
          data-timeline={visible}
          style={
            {
              "--panel": panel + "px",
              "--lane": lane + "px",
              "--rows": rows,
              "--sidebar": sidebar + "px",
            } as React.CSSProperties
          }
        >
          <div className="ff-picture">
            <button
              type="button"
              id={studio.embedded ? undefined : "editor-preview"}
              className="ff-preview"
              aria-label="Toggle playback"
              aria-pressed={playing}
              onClick={() => {
                setFlash(playing ? "pause" : "play");
                togglePlayback();
              }}
            >
              <Picture
                source={children}
                onError={error => {
                  pause();
                  studio.onError(error);
                }}
              >
                {fitPicture(children, video)}
              </Picture>
              {flash && (
                <span className="ff-flash" key={flash}>
                  {flash === "play" ? <PlayTriangle /> : <PauseSm />}
                </span>
              )}
            </button>
          </div>
          {!visible && (
            <button
              type="button"
              className="ff-restore"
              onClick={toggleTimeline}
              title="Show timeline (T)"
            >
              <ChevronDown />
              Timeline
            </button>
          )}
          <div className="ff-controls">
            {visible && !vertical && (
              <div
                className="ff-resize"
                role="separator"
                aria-label="Resize timeline"
                tabIndex={0}
                aria-valuemin={min}
                aria-valuemax={Math.floor(max)}
                aria-valuenow={panel}
                aria-orientation="horizontal"
                onPointerDown={e => {
                  if (e.button === 0)
                    e.currentTarget.setPointerCapture(e.pointerId);
                }}
                onPointerMove={e => {
                  if (e.currentTarget.hasPointerCapture(e.pointerId))
                    resize(
                      clamp(
                        viewport.current!.getBoundingClientRect().bottom -
                          e.clientY,
                        min,
                        max
                      )
                    );
                }}
                onDoubleClick={() => resize(undefined)}
                onKeyDown={e => {
                  if (e.key === "ArrowUp" || e.key === "ArrowDown") {
                    e.stopPropagation();
                    e.preventDefault();
                    resize(
                      clamp(panel + (e.key === "ArrowUp" ? 12 : -12), min, max)
                    );
                  }
                }}
              />
            )}
            <Dock
              branded={studio.logo === undefined}
              fullscreen={fullscreen}
              toggleFullscreen={toggleFullscreen}
              expanded={expanded}
              toggleProject={toggleProject}
              togglePlayback={togglePlayback}
              jump={jump}
              tools={
                <PlaybackTools
                  compact={
                    visible &&
                    (vertical || width < (video.hasAudio ? 1020 : 940))
                  }
                  zoom={visible ? zoom : undefined}
                  setZoom={setZoom}
                  shortcuts={showShortcuts}
                />
              }
            />
            {visible && (
              <Timeline
                {...transport}
                {...{ vertical, magnet, zoom, setZoom, lanes }}
              />
            )}
          </div>
        </div>
      </div>
      <dialog
        ref={modal}
        aria-labelledby={heading}
        className="ff-overlay"
        onClick={e => {
          if (e.currentTarget === e.target) e.currentTarget.close();
        }}
      >
        <div className="ff-dialog">
          <div className="ff-panel-title">
            <strong id={heading}>Keyboard shortcuts</strong>
            <button
              type="button"
              aria-label="Close"
              onClick={() => modal.current?.close()}
            >
              <X />
            </button>
          </div>
          <dl>
            {shortcuts.map(([action, ...keys]) =>
              keys[0] === "[" && !scenes.length ? null : (
                <div key={action}>
                  <dt>{action}</dt>
                  <dd>
                    {keys.map(key => (
                      <kbd key={key}>{key}</kbd>
                    ))}
                  </dd>
                </div>
              )
            )}
          </dl>
        </div>
      </dialog>
    </div>
  );
}
