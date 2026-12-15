import { cn } from "../lib/cn";
import { CopyButton } from "./copy-button";

export interface CodeBlockProps {
  code: string;
  title?: string;
  copyable?: boolean;
  className?: string;
}

export function CodeBlock({
  code,
  title,
  copyable = true,
  className,
}: CodeBlockProps) {
  return (
    <div
      className={cn(
        "overflow-hidden rounded-xl bg-surface-recessed",
        className,
      )}
    >
      {title || copyable ? (
        <div className="flex items-center justify-between border-b border-border-subtle px-3.5 py-2">
          <span className="text-[11.5px] font-medium text-text-muted">
            {title ?? "Terminal"}
          </span>
          {copyable ? <CopyButton value={code} /> : null}
        </div>
      ) : null}
      <pre className="overflow-x-auto px-3.5 py-3 font-mono text-xs leading-relaxed text-text-title">
        <code>{code}</code>
      </pre>
    </div>
  );
}
