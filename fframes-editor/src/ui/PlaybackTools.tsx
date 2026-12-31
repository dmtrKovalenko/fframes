import * as React from "react";
import {
  DotsHorizontalMoreMenu,
  Keyboard,
  Minus,
  Plus,
} from "@openai/apps-sdk-ui/components/Icon";

interface Props {
  compact: boolean;
  zoom?: number;
  setZoom: (scale: number) => void;
  shortcuts: () => void;
}

export function PlaybackTools({ compact, zoom, setZoom, shortcuts }: Props) {
  const menuId = React.useId();
  const tools = (
    <>
      {zoom !== undefined && (
        <div className="ff-zoom" role="group" aria-label="Timeline zoom">
          <button
            type="button"
            title="Zoom out (−)"
            aria-label="Zoom out"
            disabled={zoom <= 1}
            onClick={() => setZoom(zoom / 2)}
          >
            <Minus />
          </button>
          <button
            type="button"
            title="Fit timeline"
            aria-label="Fit timeline"
            onClick={() => setZoom(1)}
          >
            {Math.round(zoom * 100)}%
          </button>
          <button
            type="button"
            title="Zoom in (+)"
            aria-label="Zoom in"
            disabled={zoom >= 16}
            onClick={() => setZoom(zoom * 2)}
          >
            <Plus />
          </button>
        </div>
      )}
      <button
        type="button"
        aria-label="Keyboard shortcuts"
        title="Keyboard shortcuts (?)"
        onClick={shortcuts}
        className="ff-keys"
      >
        <Keyboard />
        {compact && "Keyboard shortcuts"}
      </button>
    </>
  );
  if (!compact) return tools;
  return (
    <>
      <button
        type="button"
        className="ff-more"
        aria-label="Player options"
        title="Player options"
        popoverTarget={menuId}
      >
        <DotsHorizontalMoreMenu />
      </button>
      <div id={menuId} className="ff-player-options" popover="auto">
        {tools}
      </div>
    </>
  );
}
