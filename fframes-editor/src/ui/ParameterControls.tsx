import * as React from "react";
import type { ParameterValue, VideoParameter } from "../renderer";
import { PanelSelect } from "./PanelSelect";
import { ResetButton } from "./ResetButton";

interface Props {
  parameters: readonly VideoParameter[];
  values: object;
  overrides: object;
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

function isLargeInteger(value: FieldProps["value"]) {
  return (
    typeof value === "string" &&
    /^-?\d+$/.test(value) &&
    !Number.isSafeInteger(Number(value))
  );
}

// Keep partial text such as "-" or "1e" while typing. Only a complete number
// changes the parameter, and only leaving an empty field unsets it.
function NumberField({
  id,
  parameter,
  value,
  change,
  exact,
}: FieldProps & { exact?: boolean }) {
  const [draft, setDraft] = React.useState<{
    text: string;
    value: FieldProps["value"];
  } | null>(null);
  // A host update, preset or reset can replace the value while we have focus.
  if (draft && draft.value !== value) setDraft(null);
  // The initial schema may have a plain number while a conditional default
  // or an override for the same parser uses units such as "2s".
  const integer = parameter.type === "integer";
  const decimal = exact || (integer && isLargeInteger(value));
  const literal = !decimal && typeof value === "string";
  return (
    <input
      id={id}
      title={parameter.help}
      type={decimal || literal ? "text" : "number"}
      inputMode={decimal ? "numeric" : undefined}
      step={integer ? 1 : "any"}
      value={draft?.text ?? String(value ?? "")}
      onChange={({ currentTarget: input }) => {
        if (decimal && !/^-?\d+$/.test(input.value)) {
          if (input.value === "" || input.value === "-")
            setDraft({ text: input.value, value });
          return;
        }
        const number = decimal ? Number(input.value) : input.valueAsNumber;
        const next =
          literal || (integer && isLargeInteger(input.value))
            ? input.value
            : number;
        setDraft({
          text: input.value,
          value: input.value === "" ? value : next,
        });
        if (input.value !== "") change(next);
      }}
      onBlur={({ currentTarget: input }) => {
        if (draft?.text === "") {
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
    case "select": {
      // A command-line argument can be empty, but cannot contain NUL.
      const resetValue =
        value === "" || parameter.choices.includes("") ? "\0" : "";
      return (
        <PanelSelect
          {...props}
          value={value === null ? resetValue : text}
          onChange={event =>
            change(
              event.currentTarget.selectedIndex === 0
                ? undefined
                : event.currentTarget.value
            )
          }
        >
          <option value={resetValue}>
            {value === null || parameter.default === null ? "Unset" : "Default"}
          </option>
          {/* Clap can accept aliases and case variants outside the displayed choices. */}
          {value !== null && !parameter.choices.includes(text) && (
            <option hidden value={text}>
              {text}
            </option>
          )}
          {parameter.choices.map(choice => (
            <option key={choice} value={choice}>
              {choice || "(Empty)"}
            </option>
          ))}
        </PanelSelect>
      );
    }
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
      // The DOM range control rounds both its bounds and its value to doubles.
      if (
        parameter.type === "integer" &&
        parameter.range?.some(bound => !Number.isSafeInteger(bound))
      )
        return <NumberField {...{ id, parameter, value, change }} exact />;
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
  overrides,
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
        const value = data[name] ?? null;
        return (
          <div key={name} title={help}>
            <label htmlFor={id}>{label}</label>
            {(control === "slider" || control === "color") && (
              <output htmlFor={id}>{String(value ?? "Unset")}</output>
            )}
            {Object.hasOwn(overrides, name) &&
              value !== null &&
              control !== "select" &&
              control !== "number" && (
                <ResetButton
                  label={
                    (parameter.default === null ? "Unset " : "Reset ") + label
                  }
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
