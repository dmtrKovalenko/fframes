import * as React from "react";
import { renderEditor } from "./fframes-editor.js";
import type {
  EditorHandle,
  ParameterizedPlayerOptions,
  PlayerOptions,
} from "./Studio.js";
import type {
  ParameterDraft,
  ParameterOverrides,
  ParameterizedRenderer,
  VideoRenderer,
} from "./renderer.js";

interface HostProps {
  /** Shown until the first frame is ready. */
  fallback?: React.ReactNode;
  className?: string;
  /** Give the player a height here or through className. */
  style?: React.CSSProperties;
}

type Mounted = "container" | "initialValues";

/** The ref of a Player for a project with Rust parameters. */
export type PlayerHandle<
  T extends object,
  Inputs extends object = T,
> = EditorHandle<ParameterDraft<T, Inputs>, ParameterOverrides<Inputs>>;

/** Props of a Player for a project with Rust parameters. */
export type ParameterizedPlayerProps<
  T extends object,
  Inputs extends object = T,
> = Omit<ParameterizedPlayerOptions<T, Inputs>, Mounted> &
  HostProps & {
    /** From loadRenderer. Create it once, outside the component. You own and dispose of it. */
    renderer:
      | ParameterizedRenderer<T, Inputs>
      | Promise<ParameterizedRenderer<T, Inputs>>;
    /** Overrides of the Rust defaults, drawn as they change. Store edits from onChange here. */
    values?: ParameterOverrides<Inputs>;
    ref?: React.Ref<PlayerHandle<T, Inputs>>;
  };

/** Props of a Player for a project that takes its data from the host. */
export type PlayerProps<T extends object> = Omit<PlayerOptions<T>, Mounted> &
  HostProps & {
    /** From loadRenderer. Create it once, outside the component. You own and dispose of it. */
    renderer: VideoRenderer<T> | Promise<VideoRenderer<T>>;
    /** Complete data for the frame hooks, drawn as it changes. */
    values: T;
    ref?: React.Ref<EditorHandle<T>>;
  };

type Data = Record<string, unknown>;

/** Only fields the host changed. A removed field returns to its default. */
function changes(next: Data, previous: Data, current: Data) {
  const patch: Data = {};
  for (const key of new Set([...Object.keys(previous), ...Object.keys(next)]))
    if (
      !Object.is(next[key], previous[key]) &&
      !Object.is(next[key], current[key])
    )
      patch[key] = next[key];
  return patch;
}

/**
 * The player as a React component. Event callbacks and values follow the props.
 * Other options apply when it mounts. Change its key to apply them again.
 *
 * @example
 * const renderer = loadRenderer<HelloWorldData>(import("./editor-bridge/pkg"));
 *
 * <Player renderer={renderer} values={inputs} onChange={setInputs} style={{ height: 600 }} />
 */
export function Player<T extends object, Inputs extends object = T>(
  props: ParameterizedPlayerProps<T, Inputs>
): React.ReactElement;
export function Player<T extends object>(
  props: PlayerProps<T>
): React.ReactElement;
export function Player(input: object) {
  const props = input as PlayerProps<Data>;
  const { renderer, values, fallback, className, style, ref } = props;
  const container = React.useRef<HTMLDivElement>(null);
  const latest = React.useRef(props);
  // The values last passed by the host, and those last accepted by the player.
  const passed = React.useRef<Data>({});
  const accepted = React.useRef<Data>({});
  const [player, setPlayer] = React.useState<EditorHandle<Data> | null>(null);
  const [ready, setReady] = React.useState(false);
  React.useLayoutEffect(() => {
    latest.current = props;
  });

  React.useEffect(() => {
    let active = true;
    let mounted: EditorHandle<Data> | undefined;
    async function open() {
      const project = await renderer;
      if (!active) return;
      const {
        renderer: _renderer,
        values: initialValues,
        fallback: _fallback,
        className: _className,
        style: _style,
        ref: _ref,
        ...options
      } = latest.current;
      passed.current = accepted.current = initialValues ?? {};
      mounted = renderEditor(project, {
        ...options,
        initialValues,
        container: container.current!,
        onFrame: frame => latest.current.onFrame?.(frame),
        onPlay: () => latest.current.onPlay?.(),
        onPause: () => latest.current.onPause?.(),
        onEnded: () => latest.current.onEnded?.(),
        onRenderProgress: done => latest.current.onRenderProgress?.(done),
        onError: error => latest.current.onError?.(error),
        onChange(next) {
          accepted.current = next;
          latest.current.onChange?.(next);
        },
      });
      setPlayer(mounted);
      await mounted.ready;
      if (active) setReady(true);
    }
    open().catch(error => {
      // Once mounted, the player reports its own errors.
      if (active && !mounted)
        latest.current.onError?.(
          error instanceof Error ? error : new Error(String(error))
        );
    });
    return () => {
      active = false;
      setPlayer(null);
      setReady(false);
      void mounted?.dispose();
    };
  }, [renderer]);

  React.useEffect(() => {
    if (!player || !values) return;
    // An edit made in the panel comes back through the host's state. Sending it
    // again could overwrite what the user has typed since.
    const patch = changes(values, passed.current, accepted.current);
    passed.current = values;
    if (Object.keys(patch).length) player.update(patch);
  }, [player, values]);
  React.useImperativeHandle(ref, () => player!, [player]);

  return (
    <div className={className} style={{ position: "relative", ...style }}>
      <div ref={container} style={{ width: "100%", height: "100%" }} />
      {!ready && fallback && (
        <div style={{ position: "absolute", inset: 0 }}>{fallback}</div>
      )}
    </div>
  );
}
