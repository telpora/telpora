import * as React from "react";
import { CaretRightIcon } from "@phosphor-icons/react";
import { cn } from "../lib/cn";

export interface ResourceListProps {
  /** Wrap rows inside a borderless rounded-2xl bg-card container (true by default; set false inside flush SectionCard). */
  contained?: boolean;
  emptyState?: React.ReactNode;
  className?: string;
  children: React.ReactNode;
}

export function ResourceList({
  contained = true,
  emptyState,
  className,
  children,
}: ResourceListProps) {
  const count = React.Children.count(children);
  if (count === 0 && emptyState) {
    return <>{emptyState}</>;
  }

  return (
    <div
      data-surface={contained ? "card" : undefined}
      className={cn(
        "@container/resource-list divide-y divide-border-subtle",
        contained && "overflow-hidden rounded-2xl bg-card",
        className,
      )}
    >
      {children}
    </div>
  );
}

export interface ResourceRowProps {
  leading?: React.ReactNode;
  title: React.ReactNode;
  subtitle?: React.ReactNode;
  meta?: React.ReactNode;
  status?: React.ReactNode;
  actions?: React.ReactNode;
  /** Optional expanded body rendered calmly underneath the primary row (e.g., inline DNS setup). */
  expandedContent?: React.ReactNode;
  active?: boolean;
  showChevron?: boolean;
  onClick?: () => void;
  href?: string;
  className?: string;
}

export function ResourceRow({
  leading,
  title,
  subtitle,
  meta,
  status,
  actions,
  expandedContent,
  active = false,
  showChevron = false,
  onClick,
  href,
  className,
}: ResourceRowProps) {
  const interactive = Boolean(onClick || href);

  return (
    <div
      className={cn(
        "group/row relative transition-colors",
        interactive && "hover:bg-surface-hover",
        active && "bg-surface-active",
        className,
      )}
    >
      {href ? (
        <a
          href={href}
          aria-label={typeof title === "string" ? title : undefined}
          className="absolute inset-0 z-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
        />
      ) : null}

      <div
        role={onClick && !href ? "button" : undefined}
        tabIndex={onClick && !href ? 0 : undefined}
        onClick={onClick && !href ? onClick : undefined}
        onKeyDown={
          onClick && !href
            ? (e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  onClick();
                }
              }
            : undefined
        }
        className={cn(
          "flex flex-wrap items-center gap-3 px-4 py-3.5 sm:flex-nowrap sm:gap-4",
          onClick && !href && "cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring",
        )}
      >
        {leading ? (
          <div className="relative z-10 flex size-9 shrink-0 items-center justify-center rounded-xl bg-surface-recessed text-text-title [&_svg]:size-[18px]">
            {leading}
          </div>
        ) : null}

        <div className="min-w-0 flex-1 space-y-0.5">
          <div className="flex flex-wrap items-center gap-2 text-[14px] font-medium text-text-heading">
            {title}
          </div>
          {subtitle ? (
            <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-text-secondary">
              {subtitle}
            </div>
          ) : null}
        </div>

        {meta ? (
          <div className="relative z-10 hidden shrink-0 items-center gap-2 text-xs text-text-secondary @xl/resource-list:flex">
            {meta}
          </div>
        ) : null}

        {status ? (
          <div className="relative z-10 shrink-0">{status}</div>
        ) : null}

        {actions ? (
          <div
            className="relative z-20 flex shrink-0 items-center gap-1.5"
            onClick={(e) => e.stopPropagation()}
          >
            {actions}
          </div>
        ) : null}

        {showChevron ? (
          <CaretRightIcon
            size={15}
            className="shrink-0 text-text-hint transition-transform group-hover/row:translate-x-0.5 group-hover/row:text-foreground"
          />
        ) : null}
      </div>

      {expandedContent ? (
        <div
          className="relative z-10 border-t border-border-subtle px-4 py-3.5"
          onClick={(e) => e.stopPropagation()}
        >
          {expandedContent}
        </div>
      ) : null}
    </div>
  );
}
