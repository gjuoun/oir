import type * as React from "react";
import { BGButton } from "./bg/button";

// Bigface's small mono "copy" pill. The delegated click handler in DocsLayout copies data-copy and
// swaps the label for 1.5s (data-swap="on" keeps data-label to restore).
export interface CopyButtonProps extends React.ComponentProps<"button"> {
  value: string;
  label?: string;
  ariaLabel?: string;
}

export function CopyButton({
  value,
  label = "复制",
  ariaLabel = "复制代码",
  ...props
}: CopyButtonProps) {
  return (
    <BGButton
      tone="copy"
      data-copy={value}
      data-swap="on"
      data-label={label}
      aria-label={ariaLabel}
      {...props}
    >
      {label}
    </BGButton>
  );
}
