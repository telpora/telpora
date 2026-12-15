import * as React from "react";
import { CheckIcon, MoonIcon, SunIcon } from "@phosphor-icons/react";
import { cn } from "../lib/cn";
import { Badge } from "../primitives/badge";
import { TelporaMark } from "./telpora-mark";

export interface AuthCardShellProps {
  title?: React.ReactNode;
  description?: React.ReactNode;
  badge?: string;
  brandName?: string;
  topBanner?: React.ReactNode;
  topRight?: React.ReactNode;
  theme?: "light" | "dark";
  onToggleTheme?: () => void;
  footer?: React.ReactNode;
  maxWidth?: "sm" | "md" | "lg" | "2xl";
  /** Optional drag header for borderless desktop windows. */
  desktopHeader?: React.ReactNode;
  className?: string;
  cardClassName?: string;
  children: React.ReactNode;
}

const MAX_WIDTHS = {
  sm: "max-w-[396px]",
  md: "max-w-[440px]",
  lg: "max-w-lg",
  "2xl": "max-w-2xl",
} as const;

export function AuthCardShell({
  title,
  description,
  badge,
  brandName = "telpora",
  topBanner,
  topRight,
  theme,
  onToggleTheme,
  footer,
  maxWidth = "md",
  desktopHeader,
  className,
  cardClassName,
  children,
}: AuthCardShellProps) {
  return (
    <div
      className={cn(
        "relative flex min-h-dvh flex-col overflow-x-hidden bg-background text-foreground",
        className,
      )}
    >
      {/* Subtle ambient accent glow */}
      <div
        aria-hidden="true"
        className="pointer-events-none fixed inset-x-0 top-0 h-72 bg-[radial-gradient(ellipse_60%_50%_at_50%_-10%,var(--brand-accent-soft),transparent)]"
      />

      {desktopHeader}

      {!desktopHeader && (onToggleTheme || topRight) ? (
        <div className="relative z-10 flex items-center justify-end gap-2 px-5 pt-4">
          {topRight}
          {onToggleTheme ? (
            <button
              type="button"
              onClick={onToggleTheme}
              aria-label="Toggle color theme"
              title={theme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
              className="flex size-9 items-center justify-center rounded-xl bg-card text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground"
            >
              {theme === "dark" ? <SunIcon size={17} /> : <MoonIcon size={17} />}
            </button>
          ) : null}
        </div>
      ) : null}

      <div className="relative z-10 flex flex-1 flex-col items-center justify-center px-4 py-8 sm:py-12">
        {topBanner ? (
          <div className={cn("mb-5 w-full", MAX_WIDTHS[maxWidth])}>
            {topBanner}
          </div>
        ) : null}

        <div className={cn("w-full space-y-6", MAX_WIDTHS[maxWidth])}>
          <div className="flex flex-col items-center gap-3 text-center">
            <div className="flex items-center gap-2.5">
              <TelporaMark className="h-6 w-auto" />
              <span className="text-[19px] font-semibold tracking-tight text-text-heading lowercase">
                {brandName}
              </span>
            </div>
            {badge ? (
              <Badge variant="secondary" className="px-2.5 py-0.5">
                {badge}
              </Badge>
            ) : null}
            {title || description ? (
              <div className="space-y-1">
                {title ? (
                  <h1 className="text-[22px] font-semibold tracking-[-0.025em] text-text-heading">
                    {title}
                  </h1>
                ) : null}
                {description ? (
                  <p className="text-xs leading-relaxed text-text-secondary">
                    {description}
                  </p>
                ) : null}
              </div>
            ) : null}
          </div>

          <div
            data-surface="card"
            className={cn(
              "rounded-2xl bg-card p-6 sm:p-7",
              cardClassName,
            )}
          >
            {children}
          </div>

          {footer ? (
            <div className="text-center text-xs text-text-secondary">
              {footer}
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
}

export interface StepItem {
  label: string;
  description?: string;
  status: "done" | "current" | "pending";
}

export function StepList({
  steps,
  className,
}: {
  steps: StepItem[];
  className?: string;
}) {
  return (
    <ol className={cn("space-y-3", className)}>
      {steps.map((step, idx) => (
        <li key={step.label} className="flex items-start gap-3">
          <span
            className={cn(
              "mt-0.5 flex size-6 shrink-0 items-center justify-center rounded-full text-[11px] font-semibold tabular-nums",
              step.status === "done"
                ? "bg-success-soft text-success"
                : step.status === "current"
                  ? "bg-primary text-primary-foreground"
                  : "bg-surface-recessed text-text-hint",
            )}
          >
            {step.status === "done" ? <CheckIcon size={12} weight="bold" /> : idx + 1}
          </span>
          <div className="min-w-0 space-y-0.5">
            <p
              className={cn(
                "text-xs font-medium",
                step.status === "pending" ? "text-text-secondary" : "text-text-heading",
              )}
            >
              {step.label}
            </p>
            {step.description ? (
              <p className="text-xs text-text-muted">{step.description}</p>
            ) : null}
          </div>
        </li>
      ))}
    </ol>
  );
}
