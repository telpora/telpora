import * as React from "react";
import { CaretDownIcon, InfoIcon } from "@phosphor-icons/react";
import { cn } from "../lib/cn";
import { StatusBadge, type StatusTone } from "./status-badge";

export interface DisclosureProps {
  summary: React.ReactNode;
  description?: React.ReactNode;
  icon?: React.ReactNode;
  badge?: React.ReactNode;
  defaultOpen?: boolean;
  variant?: "card" | "nested" | "subtle";
  className?: string;
  bodyClassName?: string;
  children: React.ReactNode;
}

const DISCLOSURE_VARIANTS = {
  card: "rounded-2xl bg-card",
  nested: "rounded-xl bg-card-nested",
  subtle: "rounded-xl bg-surface-recessed/70",
} as const;

/**
 * Accessible native <details>/<summary> disclosure block with smooth CSS chevron rotation.
 */
export function Disclosure({
  summary,
  description,
  icon,
  badge,
  defaultOpen = false,
  variant = "nested",
  className,
  bodyClassName,
  children,
}: DisclosureProps) {
  return (
    <details
      open={defaultOpen}
      className={cn(
        "group/disclosure overflow-hidden",
        DISCLOSURE_VARIANTS[variant],
        className,
      )}
    >
      <summary className="disclosure-summary flex cursor-pointer items-center justify-between gap-3 px-4 py-3 select-none transition-colors hover:bg-surface-hover">
        <div className="flex min-w-0 items-center gap-3">
          {icon ? (
            <span className="flex size-8 shrink-0 items-center justify-center rounded-xl bg-surface-recessed text-text-secondary [&_svg]:size-4">
              {icon}
            </span>
          ) : null}
          <div className="min-w-0 space-y-0.5">
            <div className="flex flex-wrap items-center gap-2 text-[13.5px] font-medium text-text-heading">
              <span>{summary}</span>
              {badge}
            </div>
            {description ? (
              <p className="text-xs text-text-secondary">{description}</p>
            ) : null}
          </div>
        </div>
        <CaretDownIcon
          size={15}
          className="disclosure-chevron shrink-0 text-text-hint"
        />
      </summary>
      <div
        className={cn(
          "border-t border-border-subtle px-4 py-3.5 text-xs text-text-body",
          bodyClassName,
        )}
      >
        {children}
      </div>
    </details>
  );
}

export interface DiagnosablePillProps {
  status: StatusTone;
  label: React.ReactNode;
  /** When present (e.g. failed or pending verification), makes the pill interactive to reveal diagnostics. */
  diagnostic?: React.ReactNode;
  expanded?: boolean;
  onToggle?: () => void;
  className?: string;
}

/**
 * Openship's DiagnosablePill: passive status badge when healthy; clickable pill with info cue
 * when diagnostic details exist.
 */
export function DiagnosablePill({
  status,
  label,
  diagnostic,
  expanded,
  onToggle,
  className,
}: DiagnosablePillProps) {
  if (!diagnostic || !onToggle) {
    return <StatusBadge status={status} label={label} className={className} />;
  }

  return (
    <button
      type="button"
      onClick={onToggle}
      aria-expanded={expanded}
      className={cn(
        "inline-flex items-center gap-1 rounded-full transition-opacity hover:opacity-85 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/40",
        className,
      )}
    >
      <StatusBadge
        status={status}
        label={
          <span className="inline-flex items-center gap-1">
            <span>{label}</span>
            <InfoIcon size={12} weight="bold" />
          </span>
        }
      />
    </button>
  );
}
