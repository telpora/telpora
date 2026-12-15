import * as React from "react";
import { cn } from "../lib/cn";

export interface SplitLayoutProps {
  /** Sticky right-hand contextual rail (overview metrics, filters, quick actions, guides). */
  aside?: React.ReactNode;
  /** Rail width preset matching Openship's 300px / 320px / 340px rhythm. */
  asideWidth?: "sm" | "md" | "lg";
  /** Collapses to full-width single column (e.g. when main collection is empty). */
  collapseAside?: boolean;
  className?: string;
  mainClassName?: string;
  asideClassName?: string;
  children: React.ReactNode;
}

const ASIDE_WIDTHS = {
  sm: "lg:grid-cols-[minmax(0,1fr)_300px]",
  md: "lg:grid-cols-[minmax(0,1fr)_320px]",
  lg: "lg:grid-cols-[minmax(0,1fr)_340px]",
} as const;

export function SplitLayout({
  aside,
  asideWidth = "md",
  collapseAside = false,
  className,
  mainClassName,
  asideClassName,
  children,
}: SplitLayoutProps) {
  const showAside = Boolean(aside) && !collapseAside;

  return (
    <div
      className={cn(
        "grid grid-cols-1 gap-5 lg:items-start",
        showAside && ASIDE_WIDTHS[asideWidth],
        className,
      )}
    >
      <div className={cn("min-w-0 space-y-5", mainClassName)}>{children}</div>
      {showAside ? (
        <aside
          className={cn(
            "min-w-0 space-y-4 lg:sticky lg:top-6",
            asideClassName,
          )}
        >
          {aside}
        </aside>
      ) : null}
    </div>
  );
}

export interface MasterDetailLayoutProps {
  /** Left master rail content (rendered inside a calm borderless rounded-2xl card). */
  master: React.ReactNode;
  masterWidth?: "sm" | "md" | "lg";
  /** Right detail workspace content. */
  detail: React.ReactNode;
  className?: string;
  masterClassName?: string;
  detailClassName?: string;
}

const MASTER_WIDTHS = {
  sm: "w-[272px]",
  md: "w-[300px]",
  lg: "w-[356px]",
} as const;

/**
 * Layered master-detail workbench split (Desktop Tunnels, Stacks, Traffic).
 * Uses padded borderless cards on the canvas instead of flat background-on-background hairlines.
 */
export function MasterDetailLayout({
  master,
  masterWidth = "md",
  detail,
  className,
  masterClassName,
  detailClassName,
}: MasterDetailLayoutProps) {
  return (
    <div
      className={cn(
        "flex min-h-0 flex-1 gap-4 overflow-hidden p-4",
        className,
      )}
    >
      <aside
        data-surface="card"
        className={cn(
          "flex min-h-0 shrink-0 flex-col overflow-hidden rounded-2xl bg-card",
          MASTER_WIDTHS[masterWidth],
          masterClassName,
        )}
      >
        {master}
      </aside>
      <section
        data-surface="card"
        className={cn(
          "flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden rounded-2xl bg-card",
          detailClassName,
        )}
      >
        {detail}
      </section>
    </div>
  );
}
