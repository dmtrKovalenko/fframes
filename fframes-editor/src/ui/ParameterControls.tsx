import * as React from "react";
import type { VideoMeta, WasmController } from "../WasmController.gen";

type Value = string | number | boolean;
type Parameter = {
  name: string;
  help: string;
  value: Value | null;
  type: "integer" | "number" | "string" | "boolean";
  control: "slider" | "number" | "checkbox" | "color" | "text" | "select";
  choices: string[];
  range: [number, number] | null;
  step: number | null;
};

type Bridge = WasmController & {
  parameter_schema?: () => string;
  update_params?: (params: string) => Promise<VideoMeta>;
};

type Overrides = Record<string, Value>;

const field =
  "min-w-0 w-full rounded-lg border border-subtle bg-surface px-2 py-1.5 text-sm text-default focus-visible:outline-2 focus-visible:outline-[var(--color-ring)]";

function Control({
  param,
  value,
  change,
}: {
  param: Parameter;
  value: Value | null;
  change: (value?: Value) => void;
}) {
  const label = param.name.replaceAll("-", " ");
  const props = { "aria-label": label, title: param.help };
  const text = String(value ?? "");
  switch (param.control) {
    case "checkbox":
      return (
        <input
          {...props}
          type="checkbox"
          checked={value === true}
          onChange={e => change(e.currentTarget.checked)}
          className="size-4 justify-self-end accent-current"
        />
      );
    case "select":
      return (
        <select
          {...props}
          className={field}
          value={text}
          onChange={e => change(e.currentTarget.value || undefined)}
        >
          {param.value === null && <option value="">Unset</option>}
          {param.choices.map(choice => (
            <option key={choice}>{choice}</option>
          ))}
        </select>
      );
    case "color":
      return (
        <div className="flex items-center justify-end gap-2">
          <span className="font-mono text-xs text-secondary">{text}</span>
          <input
            {...props}
            type="color"
            value={text || "#000000"}
            className="h-7 w-10 cursor-pointer"
            onChange={e => change(e.currentTarget.value)}
          />
        </div>
      );
    case "slider":
      return (
        <div className="flex items-center gap-2">
          <input
            {...props}
            type="range"
            className="min-w-0 grow accent-current"
            min={param.range?.[0]}
            max={param.range?.[1]}
            step={param.step ?? "any"}
            value={text}
            onChange={e => change(e.currentTarget.valueAsNumber)}
          />
          <span className="min-w-9 text-right text-sm tabular">{text}</span>
        </div>
      );
    case "number":
      return (
        <input
          {...props}
          className={field}
          type="number"
          value={text}
          step={param.type === "integer" ? 1 : "any"}
          onBlur={e => {
            if (!e.currentTarget.value) change(undefined);
          }}
          onChange={e =>
            change(
              e.currentTarget.value === "" ? "" : e.currentTarget.valueAsNumber
            )
          }
        />
      );
    case "text":
      return (
        <input
          {...props}
          className={field}
          type="text"
          value={text}
          onChange={e => change(e.currentTarget.value)}
        />
      );
  }
}

// Keep the draft in the editor while fullscreen hides the project panel.
export function useParameterControls(
  bridge: Bridge,
  updateVideo: (meta: VideoMeta) => void,
  disabled: boolean
) {
  const params = React.useMemo<Parameter[]>(() => {
    if (!bridge.parameter_schema || !bridge.update_params) return [];
    return JSON.parse(bridge.parameter_schema()).params;
  }, [bridge]);
  const [draft, setDraft] = React.useState<Overrides>({});
  const [error, setError] = React.useState("");
  const pending = React.useRef<Overrides | null>(null);
  const busy = React.useRef(false);

  // Preparing audio can be asynchronous. Only one video may be replaced at a time.
  async function apply(next: Overrides) {
    setDraft(next);
    const overrides = { ...next };
    for (const param of params) {
      if (param.control === "number" && overrides[param.name] === "")
        delete overrides[param.name];
    }
    pending.current = overrides;
    if (busy.current || !bridge.update_params) return;
    busy.current = true;
    try {
      while (pending.current) {
        const values = pending.current;
        pending.current = null;
        try {
          const meta = await bridge.update_params(JSON.stringify(values));
          updateVideo(meta);
          setError("");
        } catch (err) {
          setError(String(err));
        }
      }
    } finally {
      busy.current = false;
    }
  }

  if (!params.length) return null;
  return (
    <fieldset
      data-video-params
      disabled={disabled}
      className="mx-4 min-w-0 border-b border-subtle pb-3"
    >
      <div className="mb-2 flex items-center justify-between">
        <h2 className="text-xs font-medium text-secondary">Parameters</h2>
        <button
          type="button"
          disabled={!Object.keys(draft).length}
          className="rounded px-1 py-1 text-xs text-secondary hover:text-default disabled:opacity-40"
          onClick={() => apply({})}
        >
          Reset
        </button>
      </div>
      <div className="grid gap-2.5">
        {params.map(param => {
          const name = param.name;
          function change(value?: Value) {
            const next = { ...draft };
            if (value === undefined || value === param.value) delete next[name];
            else next[name] = value;
            if (param.control === "number" && value === "") {
              setDraft(next);
              return;
            }
            void apply(next);
          }
          return (
            <label
              key={name}
              className="grid grid-cols-[minmax(0,1fr)_minmax(0,2fr)] items-center gap-2 text-sm"
            >
              <span
                className="truncate first-letter:uppercase"
                title={param.help}
              >
                {name.replaceAll("-", " ")}
              </span>
              <Control
                param={param}
                value={Object.hasOwn(draft, name) ? draft[name] : param.value}
                change={change}
              />
            </label>
          );
        })}
      </div>
      {error && (
        <p role="alert" className="mt-2 break-words text-xs text-danger">
          {error}
        </p>
      )}
    </fieldset>
  );
}
