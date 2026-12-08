import * as React from "react";
import { CheckIcon, CopyIcon } from "@phosphor-icons/react";
import { Button } from "../primitives/button";
import { cn } from "../lib/cn";
import { writeClipboardText } from "../lib/clipboard";

export interface CopyButtonProps
  extends Omit<React.ComponentProps<typeof Button>, "onClick"> {
  value: string;
  label?: string;
  copiedLabel?: string;
}

export function CopyButton({
  value,
  label,
  copiedLabel = "Copied",
  variant = "ghost",
  size = label ? "sm" : "icon-sm",
  className,
  ...props
}: CopyButtonProps) {
  const [copied, setCopied] = React.useState(false);

  const handleCopy = async () => {
    try {
      await writeClipboardText(value);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Clipboard unavailable in insecure context
    }
  };

  return (
    <Button
      type="button"
      variant={variant}
      size={size}
      onClick={handleCopy}
      aria-label={copied ? copiedLabel : (label ?? "Copy to clipboard")}
      className={cn(className)}
      {...props}
    >
      {copied ? (
        <CheckIcon size={15} className="text-success" />
      ) : (
        <CopyIcon size={15} />
      )}
      {label ? <span>{copied ? copiedLabel : label}</span> : null}
    </Button>
  );
}
