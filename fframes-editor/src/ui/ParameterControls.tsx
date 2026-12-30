import * as React from "react";
import type { ParameterValue, VideoParameter } from "../renderer";
import { PanelSelect } from "./PanelSelect";
import { ResetButton } from "./ResetButton";

interface Props {
  parameters: readonly VideoParameter[];
  values: object;
  change: (key: string, value?: ParameterValue) => void;
  reset: () => void;
  showReset: boolean;
}

interface FieldProps {
  id: string;
  parameter: VideoParameter;
  value: ParameterValue | null;
  change: (value?: ParameterValue) => void;
}

// Keep partial text such as "-" or "1e" while typing. Only a complete number
// changes the parameter, and only leaving an empty field unsets it.
function NumberField({ id, parameter, value, change }: FieldProps) {
  const [draft, setDraft] = React.useState<string | null>(null);
  return (
    <input
      id={id}
      title={parameter.help}
      type="number"
      step={parameter.type === "integer" ? 1 : "any"}
      value={draft ?? String(value ?? "")}
      onChange={({ currentTarget: input }) => {
        setDraft(input.value);
        if (input.value !== "") change(input.valueAsNumber);
      }}
      onBlur={({ currentTarget: input }) => {
        if (draft === "") {
          if (input.validity.badInput) input.value = "";
          else change(undefined);
        }
        setDraft(null);
      }}
    />
  );
}

function ParameterField({ id, parameter, value, change }: FieldProps) {
  const text = String(value ?? "");
  const props = { id, title: parameter.help };
  switch (parameter.control) {
    case "checkbox":
      return (
        <input
          {...props}
          type="checkbox"
          ref={input => {
            if (input) input.indeterminate = value === null;
          }}
          checked={value === true}
          onChange={event => change(event.currentTarget.checked)}
        />
      );
    case "select":
      return (
        <PanelSelect
          {...props}
          value={text}
          onChange={event => change(event.currentTarget.value || undefined)}
        >
          {parameter.default === null && <option value="">Unset</option>}
          {/* Clap can accept aliases and case variants outside the displayed choices. */}
          {value !== null && !parameter.choices.includes(text) && (
            <option hidden value={text}>
              {text}
            </option>
          )}
          {parameter.choices.map(choice => (
            <option key={choice}>{choice}</option>
          ))}
        </PanelSelect>
      );
    case "color":
      return (
        <input
          {...props}
          type="color"
          value={text || "#000000"}
          onChange={event => change(event.currentTarget.value)}
        />
      );
    case "slider":
      return (
        <input
          {...props}
          type="range"
          min={parameter.range?.[0]}
          max={parameter.range?.[1]}
          step={parameter.step ?? "any"}
          value={text}
          onChange={event => change(event.currentTarget.valueAsNumber)}
        />
      );
    case "number":
      return <NumberField {...{ id, parameter, value, change }} />;
    case "text":
      return (
        <input
          {...props}
          type="text"
          value={text}
          placeholder={value === null ? "Unset" : undefined}
          onChange={event => change(event.currentTarget.value)}
        />
      );
  }
}

/** The built-in panel uses the same update and reset operations as custom controls. */
export function ParameterControls({
  parameters,
  values,
  change,
  reset,
  showReset,
}: Props) {
  const prefix = React.useId();
  const data = values as Record<string, ParameterValue | undefined>;
  return (
    <div className="ff-parameters">
      {showReset && (
        <div>
          <strong>Parameters</strong>
          <ResetButton onClick={reset} />
        </div>
      )}
      {parameters.map(parameter => {
        const { name, control, help } = parameter;
        const id = prefix + name;
        const label = name.replaceAll("-", " ");
        const value = data[name] ?? parameter.default;
        return (
          <div key={name} title={help}>
            <label htmlFor={id}>{label}</label>
            {(control === "slider" || control === "color") && (
              <output htmlFor={id}>{String(value ?? "Unset")}</output>
            )}
            {parameter.default === null &&
              value !== null &&
              control !== "select" &&
              control !== "number" && (
                <ResetButton
                  label={"Unset " + label}
                  onClick={() => change(name)}
                />
              )}
            <ParameterField
              id={id}
              parameter={parameter}
              value={value}
              change={next => change(name, next)}
            />
          </div>
        );
      })}
    </div>
  );
}
