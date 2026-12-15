import { cn } from "../lib/cn";
import type { StatusTone } from "./status-badge";

export interface StatusDotProps {
  status: StatusTone;
  /** Hollow ring for subtle passive/offline states; solid dot for live active states. */
  ring?: boolean;
  pulse?: boolean;
  label?: string;
  className?: string;
}

const DOT_COLOR: Record<StatusTone, { solid: string; ring: string }> = {
  active: { solid: "bg-success", ring: "border-success" },
  pending: { solid: "bg-warning", ring: "border-warning" },
  warning: { solid: "bg-warning", ring: "border-warning" },
  error: { solid: "bg-destructive", ring: "border-destructive" },
  inactive: { solid: "bg-text-hint", ring: "border-text-hint" },
  info: { solid: "bg-info", ring: "border-info" },
};

export function StatusDot({
  status,
  ring = false,
  pulse = false,
  label,
  className,
}: StatusDotProps) {
  const color = DOT_COLOR[status];

  return (
    <span
      role={label ? "status" : undefined}
      aria-label={label}
      className={cn("inline-flex items-center gap-1.5", className)}
    >
      <span
        aria-hidden="true"
        className={cn(
          "size-2 shrink-0 rounded-full",
          ring ? cn("border-[1.75px] bg-transparent", color.ring) : color.solid,
          pulse && "animate-pulse",
        )}
      />
      {label ? <span className="text-xs text-text-secondary">{label}</span> : null}
    </span>
  );
}

const METHOD_STYLES: Record<string, string> = {
  GET: "bg-success-soft text-success",
  HEAD: "bg-surface-recessed text-text-secondary",
  POST: "bg-info-soft text-info",
  PUT: "bg-warning-soft text-warning",
  PATCH: "bg-warning-soft text-warning",
  DELETE: "bg-destructive-soft text-destructive",
  OPTIONS: "bg-surface-recessed text-text-muted",
};

export function MethodBadge({
  method,
  className,
}: {
  method: string;
  className?: string;
}) {
  const upper = method.toUpperCase();
  const style = METHOD_STYLES[upper] ?? "bg-surface-recessed text-text-secondary";

  return (
    <span
      className={cn(
        "inline-flex min-w-[46px] shrink-0 items-center justify-center rounded-md px-1.5 py-0.5 font-mono text-[11px] font-semibold tracking-tight uppercase",
        style,
        className,
      )}
    >
      {upper}
    </span>
  );
}

const PROTOCOL_STYLES: Record<string, string> = {
  HTTP: "bg-surface-recessed text-text-strong",
  HTTPS: "bg-surface-recessed text-text-strong",
  WS: "bg-info-soft text-info",
  SSE: "bg-brand-accent-soft text-foreground dark:text-brand-accent",
  TCP: "bg-warning-soft text-warning",
  SSH: "bg-warning-soft text-warning",
  FOLDER: "bg-brand-accent-soft text-foreground dark:text-brand-accent",
  STATIC: "bg-brand-accent-soft text-foreground dark:text-brand-accent",
  MCP: "bg-brand-accent-soft text-foreground dark:text-brand-accent",
};

export function ProtocolBadge({
  protocol,
  className,
}: {
  protocol: string;
  className?: string;
}) {
  const upper = protocol.toUpperCase();
  const style = PROTOCOL_STYLES[upper] ?? "bg-surface-recessed text-text-secondary";

  return (
    <span
      className={cn(
        "inline-flex shrink-0 items-center rounded-md px-2 py-0.5 font-mono text-[10.5px] font-semibold tracking-wide uppercase",
        style,
        className,
      )}
    >
      {upper}
    </span>
  );
}
