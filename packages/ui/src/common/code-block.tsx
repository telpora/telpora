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
        "overflow-hidden rounded-2xl border border-border bg-card",
        className,
      )}
    >
      {title || copyable ? (
        <div className="flex items-center justify-between border-b border-border px-3.5 py-2">
          <span className="text-xs font-medium text-muted-foreground">
            {title ?? ""}
          </span>
          {copyable ? <CopyButton value={code} /> : null}
        </div>
      ) : null}
      <pre className="overflow-x-auto p-3.5 font-mono text-xs leading-relaxed text-card-foreground">
        <code>{code}</code>
      </pre>
    </div>
  );
}
