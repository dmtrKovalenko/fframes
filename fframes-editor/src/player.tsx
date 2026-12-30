import * as React from "react";
import { mount } from "./mount";
import { playbackRate } from "./Studio.js";
import type { EditorHandle } from "./Studio.js";
import {
  loadRenderer,
  type ParameterizedController,
  type ParameterizedRenderer,
  type RenderOptions,
  type RendererOptions,
  type VideoMeta,
  type VideoModule,
  type VideoWrite,
} from "./renderer.js";
import { BarePlayer } from "./ui/BarePlayer.gen";

export interface FramePlayerOptions<T extends object> {
  /** Any element. The picture keeps its aspect ratio inside. */
  container: HTMLElement | ShadowRoot;
  /** Overrides of the Rust defaults. */
  values?: Partial<T>;
  volume?: number;
  muted?: boolean;
  loop?: boolean;
  playbackRate?: number;
}

/** Events of FramePlayer, named like those of a media element. */
export type FramePlayerEvent =
  | "loadedmetadata"
  | "play"
  | "pause"
  | "timeupdate"
  | "ended"
  | "error";

/**
 * The video picture without an interface. It has the transport of an
 * HTMLMediaElement, in seconds, so existing player controls can drive it.
 * Commands before `ready` apply once the first frame is mounted.
 */
export class FramePlayer<T extends object> extends EventTarget {
  readonly ready: Promise<VideoMeta>;
  /** The last error, set before the "error" event. */
  error: Error | null = null;
  /** The timeline after loading. Edits can change it. */
  video: VideoMeta | null = null;
  private readonly handle: EditorHandle<T>;
  private frame = 0;
  private playing = false;
  private level: number;
  private silent: boolean;
  private repeat: boolean;
  private speed: number;
  private target: number | null = null;

  constructor(
    renderer: ParameterizedRenderer<T>,
    options: FramePlayerOptions<T>
  ) {
    super();
    this.level = options.volume ?? 1;
    this.silent = options.muted ?? false;
    this.repeat = options.loop ?? false;
    this.speed = playbackRate(options.playbackRate ?? 1);
    this.handle = mount<T>({ element: <BarePlayer /> }, renderer, {
      container: options.container,
      initialValues: options.values,
      loop: this.repeat,
      volume: this.level * 100,
      muted: this.silent,
      playbackRate: this.speed,
      onFrame: frame => {
        this.frame = frame;
        this.emit("timeupdate");
      },
      onPlay: () => {
        this.playing = true;
        this.emit("play");
      },
      onPause: () => {
        this.playing = false;
        this.emit("pause");
      },
      onEnded: () => this.emit("ended"),
      onError: error => {
        this.error = error;
        this.emit("error");
      },
    });
    this.ready = this.handle.ready.then(video => {
      this.video = video;
      if (this.target !== null) this.currentTime = this.target;
      this.handle.setVolume(this.level * 100);
      if (this.silent) this.handle.setMuted(true);
      this.handle.setLoop(this.repeat);
      this.handle.setPlaybackRate(this.speed);
      if (this.playing) this.handle.play();
      this.emit("loadedmetadata");
      return video;
    });
    this.ready.catch(() => {});
  }

  private emit(type: FramePlayerEvent) {
    this.dispatchEvent(new Event(type));
  }

  // `paused` changes with the call, before the "play" and "pause" events.
  play() {
    this.playing = true;
    if (this.video) this.handle.play();
    return Promise.resolve();
  }
  pause() {
    this.playing = false;
    if (this.video) this.handle.pause();
  }
  get paused() {
    return !this.playing;
  }
  get duration() {
    return this.video ? this.video.durationInFrames / this.video.fps : NaN;
  }
  get currentFrame() {
    return this.frame;
  }
  get currentTime() {
    return this.video ? this.frame / this.video.fps : (this.target ?? 0);
  }
  set currentTime(seconds: number) {
    this.target = seconds;
    // The epsilon keeps frame / fps * fps on its frame.
    if (!this.video) return;
    const frame = Math.floor(seconds * this.video.fps + 1e-6);
    // Like a media element, report the new position before it is drawn.
    this.frame = Math.max(0, Math.min(frame, this.video.durationInFrames - 1));
    this.handle.seek(this.frame);
  }
  get volume() {
    return this.level;
  }
  set volume(level: number) {
    this.level = level;
    if (this.video && !this.silent) this.handle.setVolume(level * 100);
  }
  get muted() {
    return this.silent;
  }
  set muted(muted: boolean) {
    this.silent = muted;
    if (this.video) this.handle.setVolume(muted ? 0 : this.level * 100);
  }
  get loop() {
    return this.repeat;
  }
  set loop(loop: boolean) {
    this.repeat = loop;
    if (this.video) this.handle.setLoop(loop);
  }
  get playbackRate() {
    return this.speed;
  }
  set playbackRate(rate: number) {
    this.speed = playbackRate(rate);
    if (this.video) this.handle.setPlaybackRate(rate);
  }

  get values(): T {
    return this.handle.getValues();
  }
  /** Merge edits into the current values. */
  update(values: Partial<T>) {
    this.handle.update(values);
  }
  render(options?: RenderOptions) {
    return this.handle.render(options);
  }
  renderTo(stream: WritableStream<VideoWrite>, options?: RenderOptions) {
    return this.handle.renderTo(stream, options);
  }
  dispose() {
    this.handle.dispose();
  }
}

export interface PlayerProps<T extends object>
  extends Omit<FramePlayerOptions<T>, "container" | "values">,
    Pick<RendererOptions<T>, "shaders" | "lockFps"> {
  /** import("./pkg"), created once outside the component. */
  project: Promise<VideoModule<ParameterizedController>>;
  /** Media file names and their URLs. A different URL loads the project again. */
  media?: Readonly<Record<string, string>>;
  /** Drawn as they change. */
  values: Partial<T>;
  onReady?: (player: FramePlayer<T>) => void;
  onError?: (error: Error) => void;
  /** Covers the picture until the first frame. */
  fallback?: React.ReactNode;
  className?: string;
  style?: React.CSSProperties;
  ref?: React.Ref<FramePlayer<T>>;
}

/** FramePlayer as a component. It loads the project and disposes of it. */
export function Player<T extends object>(props: PlayerProps<T>) {
  const { project, media, values, className, style, fallback } = props;
  const container = React.useRef<HTMLDivElement>(null);
  const latest = React.useRef(props);
  const [player, setPlayer] = React.useState<FramePlayer<T> | null>(null);
  const files = JSON.stringify(media);
  React.useLayoutEffect(() => {
    latest.current = props;
  });

  React.useEffect(() => {
    let active = true;
    let opened: FramePlayer<T> | undefined;
    let renderer: ParameterizedRenderer<T> | undefined;
    const fail = (error: unknown) => {
      if (active)
        latest.current.onError?.(
          error instanceof Error ? error : new Error(String(error))
        );
    };
    async function open() {
      const { shaders, lockFps } = latest.current;
      renderer = await loadRenderer<T>(project, {
        dynamicMediaFolder: media,
        shaders,
        lockFps,
      });
      if (!active) return renderer.dispose();
      opened = new FramePlayer(renderer, {
        ...latest.current,
        container: container.current!,
      });
      opened.addEventListener("error", () => fail(opened!.error));
      await opened.ready;
      if (!active) return;
      setPlayer(opened);
      latest.current.onReady?.(opened);
    }
    // The player reports its own errors.
    open().catch(error => opened || fail(error));
    return () => {
      active = false;
      setPlayer(null);
      opened?.dispose();
      renderer?.dispose();
    };
  }, [project, files]);

  React.useEffect(() => player?.update(values), [player, values]);
  React.useImperativeHandle(props.ref, () => player!, [player]);

  return (
    <div className={className} style={{ position: "relative", ...style }}>
      <div ref={container} style={{ width: "100%", height: "100%" }} />
      {!player && fallback}
    </div>
  );
}
