import * as React from "react";
import { ChevronDown } from "@openai/apps-sdk-ui/components/Icon";

export function PanelSelect(props: React.ComponentPropsWithoutRef<"select">) {
  return (
    <span className="ff-select">
      <select {...props} />
      <ChevronDown aria-hidden="true" />
    </span>
  );
}
