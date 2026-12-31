import * as React from "react";
import { ArrowRotateCcw } from "@openai/apps-sdk-ui/components/Icon";

export function ResetButton({
  onClick,
  label = "Reset changes",
}: {
  onClick: () => void;
  label?: string;
}) {
  return (
    <button
      type="button"
      className="ff-reset"
      aria-label={label}
      title={label}
      onClick={onClick}
    >
      <ArrowRotateCcw aria-hidden="true" />
    </button>
  );
}
