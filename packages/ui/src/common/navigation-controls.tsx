import * as React from "react";
import { ListBulletsIcon, SquaresFourIcon } from "@phosphor-icons/react";
import { cn } from "../lib/cn";

export interface UnderlineTabItem {
  id: string;
  label: React.ReactNode;
  icon?: React.ReactNode;
  count?: number;
  href?: string;
  disabled?: boolean;
}

export interface UnderlineTabsProps {
  items: UnderlineTabItem[];
  value: string;
  onValueChange?: (id: string) => void;
  renderLink?: (
    item: UnderlineTabItem,
    className: string,
    content: React.ReactNode,
  ) => React.ReactNode;
  trailing?: React.ReactNode;
  className?: string;
}

/**
 * Openship-grade horizontal underline tabs with subtle count badges and deep-link support.
 */
export function UnderlineTabs({
  items,
  value,
  onValueChange,
  renderLink,
  trailing,
  className,
}: UnderlineTabsProps) {
  return (
    <div
      className={cn(
        "flex items-center justify-between gap-4 border-b border-border-subtle",
        className,
      )}
    >
      <div
        role="tablist"
        className="flex min-w-0 items-center gap-1 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
      >
        {items.map((item) => {
          const active = item.id === value;
          const tabClass = cn(
            "relative inline-flex shrink-0 items-center gap-2 px-3.5 pt-1.5 pb-2.5 text-[13.5px] font-medium whitespace-nowrap transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring/40",
            active
              ? "text-text-heading"
              : "text-text-secondary hover:text-text-title",
            item.disabled && "pointer-events-none opacity-45",
            "after:absolute after:inset-x-3 after:bottom-0 after:h-0.5 after:rounded-full after:bg-foreground after:transition-opacity dark:after:bg-brand-accent",
            active ? "after:opacity-100" : "after:opacity-0",
          );

          const content = (
            <>
              {item.icon ? (
                <span className="[&_svg]:size-4">{item.icon}</span>
              ) : null}
              <span>{item.label}</span>
              {item.count !== undefined ? (
                <span
                  className={cn(
                    "rounded-full px-1.5 py-0.5 font-mono text-[11px] leading-none tabular-nums",
                    active
                      ? "bg-surface-active text-text-heading"
                      : "bg-surface-recessed text-text-muted",
                  )}
                >
                  {item.count}
                </span>
              ) : null}
            </>
          );

          if (renderLink && item.href) {
            return (
              <React.Fragment key={item.id}>
                {renderLink(item, tabClass, content)}
              </React.Fragment>
            );
          }

          if (item.href) {
            return (
              <a
                key={item.id}
                href={item.href}
                role="tab"
                aria-selected={active}
                className={tabClass}
              >
                {content}
              </a>
            );
          }

          return (
            <button
              key={item.id}
              type="button"
              role="tab"
              aria-selected={active}
              disabled={item.disabled}
              onClick={() => onValueChange?.(item.id)}
              className={tabClass}
            >
              {content}
            </button>
          );
        })}
      </div>
      {trailing ? (
        <div className="hidden shrink-0 items-center gap-2 pb-1.5 sm:flex">
          {trailing}
        </div>
      ) : null}
    </div>
  );
}

export interface SegmentedOption<T extends string = string> {
  value: T;
  label: React.ReactNode;
  icon?: React.ReactNode;
  badge?: React.ReactNode;
  disabled?: boolean;
}

export interface SegmentedControlProps<T extends string = string> {
  options: SegmentedOption<T>[];
  value: T;
  onValueChange: (value: T) => void;
  size?: "sm" | "default";
  fullWidth?: boolean;
  ariaLabel?: string;
  className?: string;
}

/**
 * Canonical recessed segmented control replacing all bespoke button-pill groups.
 */
export function SegmentedControl<T extends string = string>({
  options,
  value,
  onValueChange,
  size = "default",
  fullWidth = false,
  ariaLabel,
  className,
}: SegmentedControlProps<T>) {
  return (
    <div
      role="tablist"
      aria-label={ariaLabel}
      className={cn(
        "inline-flex items-center gap-0.5 rounded-xl bg-surface-recessed p-1",
        fullWidth && "flex w-full",
        className,
      )}
    >
      {options.map((opt) => {
        const active = opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            role="tab"
            aria-selected={active}
            disabled={opt.disabled}
            onClick={() => onValueChange(opt.value)}
            className={cn(
              "inline-flex items-center justify-center gap-1.5 rounded-lg font-medium whitespace-nowrap transition-all outline-none focus-visible:ring-2 focus-visible:ring-ring/40 disabled:pointer-events-none disabled:opacity-45",
              fullWidth && "flex-1",
              size === "sm"
                ? "h-7 px-2.5 text-xs [&_svg]:size-3.5"
                : "h-8 px-3 text-xs [&_svg]:size-3.5",
              active
                ? "bg-card text-text-heading shadow-xs"
                : "text-text-secondary hover:text-text-title",
            )}
          >
            {opt.icon}
            <span>{opt.label}</span>
            {opt.badge}
          </button>
        );
      })}
    </div>
  );
}

export interface PillSwitcherItem {
  id: string;
  label: React.ReactNode;
  count?: number;
  icon?: React.ReactNode;
}

export interface PillSwitcherProps {
  items: PillSwitcherItem[];
  value: string;
  onValueChange: (id: string) => void;
  ariaLabel?: string;
  className?: string;
}

/**
 * Horizontally scrollable pill strip with subtle edge fade for long scope/resource lists.
 */
export function PillSwitcher({
  items,
  value,
  onValueChange,
  ariaLabel,
  className,
}: PillSwitcherProps) {
  return (
    <div
      role="tablist"
      aria-label={ariaLabel}
      className={cn(
        "flex items-center gap-1.5 overflow-x-auto py-0.5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden",
        className,
      )}
    >
      {items.map((item) => {
        const active = item.id === value;
        return (
          <button
            key={item.id}
            type="button"
            role="tab"
            aria-selected={active}
            onClick={() => onValueChange(item.id)}
            className={cn(
              "inline-flex shrink-0 items-center gap-1.5 rounded-full px-3 py-1 text-xs font-medium whitespace-nowrap transition-colors",
              active
                ? "bg-primary text-primary-foreground"
                : "bg-surface-recessed text-text-secondary hover:bg-surface-active hover:text-foreground",
            )}
          >
            {item.icon ? <span className="[&_svg]:size-3.5">{item.icon}</span> : null}
            <span>{item.label}</span>
            {item.count !== undefined ? (
              <span className="font-mono text-[11px] opacity-75 tabular-nums">
                {item.count}
              </span>
            ) : null}
          </button>
        );
      })}
    </div>
  );
}

export interface ViewToggleProps {
  value: "list" | "grid";
  onValueChange: (value: "list" | "grid") => void;
  className?: string;
}

export function ViewToggle({
  value,
  onValueChange,
  className,
}: ViewToggleProps) {
  return (
    <div
      role="group"
      aria-label="View layout"
      className={cn(
        "inline-flex items-center gap-0.5 rounded-xl bg-surface-recessed p-1",
        className,
      )}
    >
      <button
        type="button"
        aria-label="List view"
        aria-pressed={value === "list"}
        onClick={() => onValueChange("list")}
        className={cn(
          "flex size-7 items-center justify-center rounded-lg transition-colors",
          value === "list"
            ? "bg-card text-text-heading shadow-xs"
            : "text-text-muted hover:text-foreground",
        )}
      >
        <ListBulletsIcon size={15} />
      </button>
      <button
        type="button"
        aria-label="Grid view"
        aria-pressed={value === "grid"}
        onClick={() => onValueChange("grid")}
        className={cn(
          "flex size-7 items-center justify-center rounded-lg transition-colors",
          value === "grid"
            ? "bg-card text-text-heading shadow-xs"
            : "text-text-muted hover:text-foreground",
        )}
      >
        <SquaresFourIcon size={15} />
      </button>
    </div>
  );
}
