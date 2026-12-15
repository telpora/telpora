import * as React from "react";
import { cn } from "../lib/cn";

export interface SettingsNavItem {
  id: string;
  label: string;
  description?: string;
  icon?: React.ReactNode;
  badge?: React.ReactNode;
}

export interface SettingsLayoutProps {
  items: SettingsNavItem[];
  activeId: string;
  onSelect: (id: string) => void;
  navTitle?: string;
  /** Optional footer block below the sticky settings navigation card. */
  navFooter?: React.ReactNode;
  className?: string;
  contentClassName?: string;
  children: React.ReactNode;
}

/**
 * Openship-inspired 2-pane Settings shell:
 * Content column on the left + sticky right navigation card on desktop (eliminating double-left-sidebars!),
 * automatically collapsing to a horizontal scrollable pill strip on mobile.
 */
export function SettingsLayout({
  items,
  activeId,
  onSelect,
  navTitle = "Sections",
  navFooter,
  className,
  contentClassName,
  children,
}: SettingsLayoutProps) {
  return (
    <div className={cn("space-y-5", className)}>
      {/* Mobile / narrow-desktop wrapping pill strip */}
      <nav
        aria-label={navTitle}
        className="flex flex-wrap items-center gap-1.5 lg:hidden"
      >
        {items.map((item) => {
          const active = item.id === activeId;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => onSelect(item.id)}
              aria-current={active ? "page" : undefined}
              className={cn(
                "inline-flex shrink-0 items-center gap-2 rounded-xl px-3.5 py-2 text-xs font-medium transition-colors",
                active
                  ? "bg-primary text-primary-foreground"
                  : "bg-card text-text-secondary hover:bg-surface-hover hover:text-foreground",
              )}
            >
              {item.icon ? (
                <span className="[&_svg]:size-4">{item.icon}</span>
              ) : null}
              <span>{item.label}</span>
              {item.badge}
            </button>
          );
        })}
      </nav>

      {/* Desktop 2-pane: primary settings sections + calm sticky right rail */}
      <div className="grid grid-cols-1 gap-6 lg:grid-cols-[minmax(0,1fr)_240px] lg:items-start">
        <div className={cn("min-w-0 space-y-5", contentClassName)}>
          {children}
        </div>

        <aside className="hidden space-y-4 lg:sticky lg:top-6 lg:block">
          <nav
            aria-label={navTitle}
            data-surface="card"
            className="rounded-2xl bg-card p-2.5"
          >
            {navTitle ? (
              <p className="px-2.5 pt-1 pb-2 text-[11px] font-semibold tracking-wider text-text-hint uppercase">
                {navTitle}
              </p>
            ) : null}
            <div className="space-y-0.5">
              {items.map((item) => {
                const active = item.id === activeId;
                return (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => onSelect(item.id)}
                    aria-current={active ? "page" : undefined}
                    className={cn(
                      "flex w-full items-center gap-2.5 rounded-xl px-3 py-2 text-left text-[13.5px] font-medium transition-colors",
                      active
                        ? "bg-surface-active text-text-heading"
                        : "text-text-secondary hover:bg-surface-hover hover:text-text-title",
                    )}
                  >
                    {item.icon ? (
                      <span
                        className={cn(
                          "flex shrink-0 items-center justify-center [&_svg]:size-4",
                          active && "text-foreground dark:text-brand-accent",
                        )}
                      >
                        {item.icon}
                      </span>
                    ) : null}
                    <span className="min-w-0 flex-1 truncate">{item.label}</span>
                    {item.badge}
                  </button>
                );
              })}
            </div>
          </nav>
          {navFooter}
        </aside>
      </div>
    </div>
  );
}

export interface SettingRowProps {
  title: React.ReactNode;
  description?: React.ReactNode;
  badge?: React.ReactNode;
  control: React.ReactNode;
  className?: string;
}

/**
 * Standardized label + hint + right-aligned control row for Settings SectionCards.
 */
export function SettingRow({
  title,
  description,
  badge,
  control,
  className,
}: SettingRowProps) {
  return (
    <div
      className={cn(
        "flex flex-col gap-3 px-5 py-4 sm:flex-row sm:items-center sm:justify-between sm:gap-6",
        className,
      )}
    >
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
      <div className="flex shrink-0 items-center gap-2">{control}</div>
    </div>
  );
}
