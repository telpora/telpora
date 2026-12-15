import * as React from "react";
import { ArrowLeftIcon } from "@phosphor-icons/react";
import { cn } from "../lib/cn";

export interface PageHeaderProps {
  title: React.ReactNode;
  description?: React.ReactNode;
  actions?: React.ReactNode;
  eyebrow?: React.ReactNode;
  leading?: React.ReactNode;
  badge?: React.ReactNode;
  backLabel?: string;
  onBack?: () => void;
  className?: string;
}

export function PageHeader({
  title,
  description,
  actions,
  eyebrow,
  leading,
  badge,
  backLabel,
  onBack,
  className,
}: PageHeaderProps) {
  return (
    <div className={cn("space-y-2.5", className)}>
      {onBack ? (
        <button
          type="button"
          onClick={onBack}
          className="inline-flex items-center gap-1.5 text-xs font-medium text-muted-foreground transition-colors hover:text-foreground"
        >
          <ArrowLeftIcon size={14} />
          <span>{backLabel ?? "Back"}</span>
        </button>
      ) : null}
      <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
        <div className="flex min-w-0 items-start gap-3.5">
          {leading ? (
            <div className="flex size-10 shrink-0 items-center justify-center rounded-xl bg-surface-recessed text-foreground dark:text-brand-accent [&_svg]:size-5">
              {leading}
            </div>
          ) : null}
          <div className="min-w-0 space-y-1">
            {eyebrow ? (
              <div className="text-[11px] font-semibold tracking-wider text-text-hint uppercase">
                {eyebrow}
              </div>
            ) : null}
            <div className="flex flex-wrap items-center gap-2.5">
              <h1 className="truncate text-[22px] leading-tight font-semibold tracking-[-0.025em] text-text-heading">
                {title}
              </h1>
              {badge}
            </div>
            {description ? (
              <p className="text-xs leading-relaxed text-text-secondary">
                {description}
              </p>
            ) : null}
          </div>
        </div>
        {actions ? (
          <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div>
        ) : null}
      </div>
    </div>
  );
}
