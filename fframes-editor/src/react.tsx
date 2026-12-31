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

function same(a: unknown, b: unknown) {
  return (
    Object.is(a, b) ||
    (typeof a === "object" &&
      typeof b === "object" &&
      JSON.stringify(a) === JSON.stringify(b))
  );
}

/** Fields that differ between two sets of values. A removed field returns to its default. */
function changes(next: Data, previous: Data) {
  const patch: Data = {};
  for (const key of new Set([...Object.keys(previous), ...Object.keys(next)]))
    if (!same(next[key], previous[key])) patch[key] = next[key];
  return patch;
}

function equal(a: Data, b: Data) {
  return !Object.keys(changes(a, b)).length;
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
  const passed = React.useRef<Data>({});
  // Edits reported by onChange that the host has not passed back yet. A host can
  // store them asynchronously, so an echo may be older than the player's values.
  const reported = React.useRef<Data[]>([]);
  const [attempt, setAttempt] = React.useState(0);
  const [failed, setFailed] = React.useState(false);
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
      passed.current = initialValues ?? {};
      reported.current = [];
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
          // The host already has the values it passed itself.
          const pending = reported.current;
          if (!pending.length && equal(next, passed.current)) return;
          pending.push(next);
          if (pending.length > 1000) pending.shift();
          latest.current.onChange?.(next);
        },
      });
      setPlayer(mounted);
      await mounted.ready;
      if (active) setReady(true);
    }
    open().catch(error => {
      if (!active) return;
      // Once mounted, the player reports and shows its own errors.
      if (mounted) setFailed(true);
      else
        latest.current.onError?.(
          error instanceof Error ? error : new Error(String(error))
        );
    });
    return () => {
      active = false;
      setPlayer(null);
      setReady(false);
      setFailed(false);
      void mounted?.dispose();
    };
  }, [renderer, attempt]);

  React.useEffect(() => {
    if (!player || !values) return;
    const echo = reported.current.findIndex(edit => equal(edit, values));
    const patch = changes(values, passed.current);
    passed.current = values;
    if (echo >= 0) reported.current.splice(0, echo + 1);
    else if (Object.keys(patch).length) {
      // A player that could not open its first values starts again with new ones.
      if (failed) setAttempt(n => n + 1);
      else player.update(patch);
    }
  }, [player, values, failed]);
  React.useImperativeHandle(ref, () => player!, [player]);

  return (
    <div className={className} style={{ position: "relative", ...style }}>
      <div ref={container} style={{ width: "100%", height: "100%" }} />
      {!ready && !failed && fallback && (
        <div style={{ position: "absolute", inset: 0 }}>{fallback}</div>
      )}
    </div>
  );
}
