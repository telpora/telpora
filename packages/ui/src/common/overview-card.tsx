import * as React from "react";
import { cn } from "../lib/cn";

export interface OverviewCardProps {
  icon?: React.ReactNode;
  title: React.ReactNode;
  action?: React.ReactNode;
  footer?: React.ReactNode;
  className?: string;
  children: React.ReactNode;
}

/**
 * Openship right-rail overview card (e.g. Mail stats / Quick actions / Workspace posture).
 */
export function OverviewCard({
  icon,
  title,
  action,
  footer,
  className,
  children,
}: OverviewCardProps) {
  return (
    <section
      data-surface="card"
      className={cn("rounded-2xl bg-card p-5 text-card-foreground", className)}
    >
      <div className="mb-3.5 flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          {icon ? (
            <span className="flex shrink-0 items-center text-text-muted [&_svg]:size-4">
              {icon}
            </span>
          ) : null}
          <h3 className="truncate text-[14px] font-semibold tracking-tight text-text-heading">
            {title}
          </h3>
        </div>
        {action ? <div className="shrink-0">{action}</div> : null}
      </div>
      <div className="space-y-1">{children}</div>
      {footer ? (
        <div className="mt-4 border-t border-border-subtle pt-3.5">{footer}</div>
      ) : null}
    </section>
  );
}

export interface MetricRowProps {
  icon?: React.ReactNode;
  iconTone?: "neutral" | "accent" | "success" | "warning" | "destructive" | "info";
  label: React.ReactNode;
  value: React.ReactNode;
  mono?: boolean;
  onClick?: () => void;
  className?: string;
}

const METRIC_ICON_TONES = {
  neutral: "bg-surface-recessed text-text-secondary",
  accent: "bg-brand-accent-soft text-foreground dark:text-brand-accent",
  success: "bg-success-soft text-success",
  warning: "bg-warning-soft text-warning",
  destructive: "bg-destructive-soft text-destructive",
  info: "bg-info-soft text-info",
} as const;

export function MetricRow({
  icon,
  iconTone = "neutral",
  label,
  value,
  mono = false,
  onClick,
  className,
}: MetricRowProps) {
  const Tag = onClick ? "button" : "div";

  return (
    <Tag
      type={onClick ? "button" : undefined}
      onClick={onClick}
      className={cn(
        "flex w-full items-center justify-between gap-3 rounded-xl px-1.5 py-2 text-left transition-colors",
        onClick && "hover:bg-surface-hover",
        className,
      )}
    >
      <span className="flex min-w-0 items-center gap-2.5">
        {icon ? (
          <span
            className={cn(
              "flex size-7 shrink-0 items-center justify-center rounded-full [&_svg]:size-3.5",
              METRIC_ICON_TONES[iconTone],
            )}
          >
            {icon}
          </span>
        ) : null}
        <span className="truncate text-xs text-text-secondary">{label}</span>
      </span>
      <span
        className={cn(
          "shrink-0 text-[13.5px] font-semibold text-text-heading tabular-nums",
          mono && "font-mono text-xs font-medium",
        )}
      >
        {value}
      </span>
    </Tag>
  );
}

export interface UsageMeterProps {
  label?: React.ReactNode;
  usedLabel?: React.ReactNode;
  limitLabel?: React.ReactNode;
  percent: number;
  /** Optional subtle tick marks (e.g. [80, 100]) for quota alerting thresholds. */
  thresholds?: number[];
  /** Override semantic fill; by default stays calm neutral below 70%, warning >=70%, destructive >=90%. */
  tone?: "auto" | "accent" | "neutral" | "success" | "warning" | "destructive";
  size?: "sm" | "md";
  hint?: React.ReactNode;
  className?: string;
}

export function UsageMeter({
  label,
  usedLabel,
  limitLabel,
  percent,
  thresholds,
  tone = "auto",
  size = "md",
  hint,
  className,
}: UsageMeterProps) {
  const clamped = Math.min(100, Math.max(0, Number.isFinite(percent) ? percent : 0));
  const resolvedTone =
    tone === "auto"
      ? clamped >= 90
        ? "destructive"
        : clamped >= 70
          ? "warning"
          : "neutral"
      : tone;

  const fillClass = {
    neutral: "bg-foreground/70 dark:bg-foreground/75",
    accent: "bg-brand-accent",
    success: "bg-success",
    warning: "bg-warning",
    destructive: "bg-destructive",
  }[resolvedTone];

  return (
    <div className={cn("space-y-2", className)}>
      {label || usedLabel || limitLabel ? (
        <div className="flex items-baseline justify-between gap-2 text-xs">
          {label ? <span className="font-medium text-text-title">{label}</span> : <span />}
          {usedLabel || limitLabel ? (
            <span className="font-mono text-xs text-text-secondary tabular-nums">
              {usedLabel ? <strong className="font-semibold text-text-heading">{usedLabel}</strong> : null}
              {usedLabel && limitLabel ? " / " : null}
              {limitLabel}
            </span>
          ) : null}
        </div>
      ) : null}

      <div
        className={cn(
          "relative w-full overflow-hidden rounded-full bg-surface-recessed",
          size === "sm" ? "h-1.5" : "h-2",
        )}
      >
        <div
          className={cn("h-full rounded-full transition-all duration-300", fillClass)}
          style={{ width: `${clamped}%` }}
        />
        {thresholds?.map((mark) => (
          <span
            key={mark}
            aria-hidden="true"
            style={{ left: `${Math.min(99, Math.max(1, mark))}%` }}
            className="pointer-events-none absolute inset-y-0 w-px bg-card/80"
          />
        ))}
      </div>

      {hint ? <p className="text-xs text-text-muted">{hint}</p> : null}
    </div>
  );
}
