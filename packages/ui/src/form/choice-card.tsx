import * as React from "react";
import { CheckCircleIcon } from "@phosphor-icons/react";
import { cn } from "../lib/cn";

export interface ChoiceCardProps {
  selected: boolean;
  onSelect: () => void;
  icon?: React.ReactNode;
  title: React.ReactNode;
  description?: React.ReactNode;
  badge?: React.ReactNode;
  disabled?: boolean;
  className?: string;
}

/**
 * Openship-inspired full-row clickable choice card (replaces tiny cramped radio/checkbox lists
 * for roles, token types, preview modes, and IP presets).
 */
export function ChoiceCard({
  selected,
  onSelect,
  icon,
  title,
  description,
  badge,
  disabled = false,
  className,
}: ChoiceCardProps) {
  return (
    <button
      type="button"
      aria-pressed={selected}
      disabled={disabled}
      onClick={onSelect}
      className={cn(
        "flex w-full items-start gap-3 rounded-xl border px-3.5 py-3 text-left transition-all outline-none focus-visible:ring-3 focus-visible:ring-ring/25 disabled:pointer-events-none disabled:opacity-45",
        selected
          ? "border-foreground/30 bg-surface-active dark:border-brand-accent/55 dark:bg-brand-accent-soft"
          : "border-border-subtle bg-card-nested hover:border-input-border-hover hover:bg-surface-hover",
        className,
      )}
    >
      {icon ? (
        <span
          className={cn(
            "mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-lg [&_svg]:size-4",
            selected
              ? "bg-primary text-primary-foreground"
              : "bg-surface-recessed text-text-secondary",
          )}
        >
          {icon}
        </span>
      ) : null}
      <div className="min-w-0 flex-1 space-y-0.5">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-[13.5px] font-medium text-text-heading">
            {title}
          </span>
          {badge}
        </div>
        {description ? (
          <p className="text-xs leading-relaxed text-text-secondary">
            {description}
          </p>
        ) : null}
      </div>
      <span
        aria-hidden="true"
        className={cn(
          "mt-1 shrink-0 transition-opacity",
          selected ? "text-foreground opacity-100 dark:text-brand-accent" : "opacity-0",
        )}
      >
        <CheckCircleIcon size={18} weight="fill" />
      </span>
    </button>
  );
}
