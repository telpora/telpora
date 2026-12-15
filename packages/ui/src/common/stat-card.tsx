import * as React from "react";
import { cn } from "../lib/cn";

export interface StatCardProps {
  label: React.ReactNode;
  value: React.ReactNode;
  hint?: React.ReactNode;
  icon?: React.ReactNode;
  className?: string;
}

export function StatCard({
  label,
  value,
  hint,
  icon,
  className,
}: StatCardProps) {
  return (
    <div
      data-surface="card"
      className={cn(
        "flex flex-col gap-2.5 rounded-2xl bg-card p-5",
        className,
      )}
    >
      <div className="flex items-center justify-between gap-2 text-xs font-medium text-text-muted">
        <span className="truncate">{label}</span>
        {icon ? (
          <span className="flex size-8 shrink-0 items-center justify-center rounded-xl bg-surface-recessed text-foreground dark:text-brand-accent [&_svg]:size-4">
            {icon}
          </span>
        ) : null}
      </div>
      <div className="text-[24px] leading-tight font-semibold tracking-tight text-text-heading tabular-nums">
        {value}
      </div>
      {hint ? <div className="text-xs text-text-secondary">{hint}</div> : null}
    </div>
  );
}
