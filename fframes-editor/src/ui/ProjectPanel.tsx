import * as React from "react";
import { Sidebar } from "@openai/apps-sdk-ui/components/Icon";
import { type Playback, useStudio } from "../Studio";
import { PanelSelect } from "./PanelSelect";
import { RenderControls } from "./RenderControls";
import { ResetButton } from "./ResetButton";
import mark from "./icons/frame-f.svg";

interface ProjectPanelProps {
  expanded: boolean;
  transport: Playback;
  media: React.ReactNode;
  toggle: () => void;
}

export function ProjectPanel({
  expanded,
  transport,
  media,
  toggle,
}: ProjectPanelProps) {
  const {
    embedded,
    video,
    title,
    logo = (
      <img
        className="ff-brand"
        src={`data:image/svg+xml;base64,${mark}`}
        alt="fframes"
      />
    ),
    presets,
    selectedPreset,
    selectPreset,
    reset,
    controls: renderControls,
    refreshPanel,
  } = useStudio();
  const [, redraw] = React.useReducer(n => n + 1, 0);
  React.useLayoutEffect(() => {
    refreshPanel.current = redraw;
    return () => {
      refreshPanel.current = null;
    };
  }, [refreshPanel]);
  const controls = renderControls(transport);
  const preset = selectedPreset();
  const id = React.useId();
  const panelId = embedded ? id : "ff-project";
  const presetId = id + "-preset";

  return (
    <aside
      id={panelId}
      className="ff-project"
      hidden={!expanded}
      aria-label="Project"
    >
      <div className="ff-panel-body">
        <div className="ff-panel-title">
          {logo && <div className="ff-project-logo">{logo}</div>}
          <div className="min-w-0 flex-1">
            <h1 className="truncate" title={title}>
              {title}
            </h1>
            <span className="ff-meta">
              {video.width} × {video.height}
            </span>
          </div>
          <button
            type="button"
            onClick={toggle}
            title="Hide project panel (E or ⌘B)"
            aria-label="Close project"
            aria-controls={panelId}
            aria-expanded={expanded}
          >
            <Sidebar aria-hidden="true" />
          </button>
        </div>
        {presets.length > 0 && (
          <div className="ff-presets">
            <label htmlFor={presetId}>Preset</label>
            <PanelSelect
              id={presetId}
              value={preset}
              onChange={event => selectPreset(Number(event.target.value))}
            >
              {preset === -1 && (
                <option disabled value={-1}>
                  Custom
                </option>
              )}
              {presets.map((label, index) => (
                <option key={index} value={index}>
                  {label}
                </option>
              ))}
            </PanelSelect>
            <ResetButton onClick={reset} />
          </div>
        )}
        {controls && <div className="ff-custom p-4 text-sm">{controls}</div>}
        {media}
      </div>
      <footer className="ff-panel-footer">
        <RenderControls />
      </footer>
    </aside>
  );
}
