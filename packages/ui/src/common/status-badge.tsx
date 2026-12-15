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
    pill: "bg-success-soft text-success",
    dot: "bg-success",
  },
  pending: {
    pill: "bg-warning-soft text-warning",
    dot: "bg-warning",
  },
  warning: {
    pill: "bg-warning-soft text-warning",
    dot: "bg-warning",
  },
  error: {
    pill: "bg-destructive-soft text-destructive",
    dot: "bg-destructive",
  },
  inactive: {
    pill: "bg-surface-recessed text-text-secondary",
    dot: "bg-text-hint",
  },
  info: {
    pill: "bg-info-soft text-info",
    dot: "bg-info",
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
        "inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11.5px] font-medium capitalize",
        styles.pill,
        className,
      )}
    >
      <span
        aria-hidden="true"
        className={cn(
          "size-1.5 shrink-0 rounded-full",
          styles.dot,
          pulse && "animate-pulse",
        )}
      />
      <span>{label ?? status}</span>
    </span>
  );
}
