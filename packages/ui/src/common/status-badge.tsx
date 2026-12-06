import * as React from "react";
import { cn } from "../lib/cn";

export type StatusTone =
  | "active"
  | "pending"
  | "warning"
  | "error"
  | "inactive"
  | "info";

const TONE_STYLES: Record<StatusTone, { pill: string; dot: string }> = {
  active: {
    pill: "bg-success/12 text-success",
    dot: "bg-success",
  },
  pending: {
    pill: "bg-warning/12 text-warning",
    dot: "bg-warning",
  },
  warning: {
    pill: "bg-warning/12 text-warning",
    dot: "bg-warning",
  },
  error: {
    pill: "bg-destructive/12 text-destructive",
    dot: "bg-destructive",
  },
  inactive: {
    pill: "bg-muted text-muted-foreground",
    dot: "bg-muted-foreground/60",
  },
  info: {
    pill: "bg-brand-accent-soft text-foreground dark:text-brand-accent",
    dot: "bg-brand-accent",
  },
};

export interface StatusBadgeProps {
  status: StatusTone;
  label?: React.ReactNode;
  pulse?: boolean;
  className?: string;
}

export function StatusBadge({
  status,
  label,
  pulse = false,
  className,
}: StatusBadgeProps) {
  const styles = TONE_STYLES[status];

  return (
    <span
      className={cn(
        "inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-medium capitalize",
        styles.pill,
        className,
      )}
    >
      <span
        aria-hidden="true"
        className={cn(
          "size-1.5 rounded-full",
          styles.dot,
          pulse && "animate-pulse",
        )}
      />
      <span>{label ?? status}</span>
    </span>
  );
}
