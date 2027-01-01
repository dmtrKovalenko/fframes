import * as React from "react";
import { Download, X } from "@openai/apps-sdk-ui/components/Icon";
import type { RenderOptions } from "../renderer";
import { useStudio } from "../Studio";
import { PanelSelect } from "./PanelSelect";

type Format = NonNullable<RenderOptions["format"]>;

/** Owns only the render started by the panel. Other jobs can run independently. */
export function RenderControls() {
  const { title, render } = useStudio();
  const [format, setFormat] = React.useState<Format>("mp4");
  const [progress, setProgress] = React.useState<number | null>(null);
  const [error, setError] = React.useState("");
  const job = React.useRef<AbortController | null>(null);
  const rendering = progress !== null;
  const label = format.toUpperCase();
  React.useEffect(() => () => job.current?.abort(), []);

  async function handleRender() {
    if (job.current) {
      job.current.abort();
      return;
    }
    const controller = new AbortController();
    job.current = controller;
    setProgress(0);
    setError("");
    try {
      const blob = await render({
        format,
        signal: controller.signal,
        // The SDK reports every frame. Only redraw the UI when the percentage changes.
        onProgress: fraction => setProgress(Math.floor(fraction * 100)),
      });
      controller.signal.throwIfAborted();
      const link = document.createElement("a");
      link.download = title + "." + format;
      link.href = URL.createObjectURL(blob);
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 30000);
    } catch (e) {
      if (!controller.signal.aborted)
        setError(e instanceof Error ? e.message : String(e));
    } finally {
      job.current = null;
      setProgress(null);
    }
  }

  return (
    <div className="ff-render">
      {rendering ? (
        <div
          className="ff-render-progress"
          role="progressbar"
          aria-label={`Rendering ${label}`}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={progress}
        >
          <div className="ff-render-label">
            <span>Rendering {label}</span>
            <span>{progress}%</span>
          </div>
          <div className="ff-render-track">
            <div className="ff-render-fill" style={{ width: `${progress}%` }} />
          </div>
        </div>
      ) : (
        <PanelSelect
          aria-label="Render format"
          value={format}
          onChange={event =>
            setFormat(event.target.value === "mp4" ? "mp4" : "webm")
          }
        >
          <option value="mp4">MP4</option>
          <option value="webm">WebM</option>
        </PanelSelect>
      )}
      <button
        type="button"
        className={rendering ? "ff-cancel-render" : "ff-render-button"}
        onClick={handleRender}
        aria-label={rendering ? "Cancel render" : "Render"}
        title={rendering ? "Cancel render" : `Render and download ${label}`}
      >
        {rendering ? (
          <X />
        ) : (
          <>
            <Download />
            Render
          </>
        )}
      </button>
      {error && (
        <div role="alert">
          {error}
          <button
            type="button"
            aria-label="Dismiss error"
            onClick={() => setError("")}
          >
            <X />
          </button>
        </div>
      )}
    </div>
  );
}
