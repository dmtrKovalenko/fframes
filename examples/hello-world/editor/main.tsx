import * as React from "react";
import initWasm, { create_wasm_bridge } from "./editor-bridge/pkg";
import { renderEditor } from "@fframes/editor";
import { createHelloWorldRenderer } from "./renderer";
import "@fframes/editor/dist/fframes-editor.css";

await initWasm();
const bridge = create_wasm_bridge();
const renderer = createHelloWorldRenderer(bridge);
const editor = renderEditor(renderer, {
  title: "Hello World",
  presets: [
    { label: "Original", values: renderer.defaults },
    {
      label: "Ocean",
      values: {
        slug: "Ocean!",
        accent: "#12416c",
        square: "#03b5b0",
        "square-size": 160,
      },
    },
    {
      label: "Sunset",
      values: {
        greeting: "Good evening!",
        accent: "#742447",
        square: "#ff6b35",
        "square-size": 120,
        "show-timecode": false,
      },
    },
  ],
  Controls({ values, parameters, update }) {
    function slider(name: "size" | "square-size", label: string) {
      const parameter = parameters.find(param => param.name === name);
      if (!parameter?.range) return null;
      return (
        <label>
          {label} <output>{values[name]} px</output>
          <input
            aria-label={label}
            type="range"
            min={parameter.range[0]}
            max={parameter.range[1]}
            step={parameter.step ?? "any"}
            value={values[name]}
            onChange={event => update({ [name]: event.target.valueAsNumber })}
          />
        </label>
      );
    }
    return (
      <div className="ff-parameters">
        <label>
          Greeting
          <input
            aria-label="Greeting text"
            type="text"
            value={values.greeting ?? `Hello ${values.slug}`}
            onChange={event => update({ greeting: event.target.value })}
          />
        </label>
        <label>
          Text color
          <input
            type="color"
            value={values.accent}
            onChange={event => update({ accent: event.target.value })}
          />
        </label>
        {slider("size", "Heading size")}
        <label>
          Square color
          <input
            type="color"
            value={values.square}
            onChange={event => update({ square: event.target.value })}
          />
        </label>
        {slider("square-size", "Square size")}
        <label>
          Show frame details
          <input
            type="checkbox"
            checked={values["show-timecode"]}
            onChange={event =>
              update({ "show-timecode": event.target.checked })
            }
          />
        </label>
      </div>
    );
  },
});

import.meta.hot?.dispose(() => {
  editor.dispose();
  renderer.dispose();
  bridge.free();
});
