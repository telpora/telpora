import * as React from "react";
import { cn } from "../lib/cn";

export interface SectionCardProps
  extends Omit<React.HTMLAttributes<HTMLElement>, "title"> {
  /** Optional header icon rendered inside a calm rounded-xl tile. */
  icon?: React.ReactNode;
  iconTone?: "neutral" | "accent" | "success" | "warning" | "destructive" | "info";
  title?: React.ReactNode;
  description?: React.ReactNode;
  badge?: React.ReactNode;
  actions?: React.ReactNode;
  footer?: React.ReactNode;
  /** Flush mode removes body padding so ResourceList / divide-y rows sit edge-to-edge cleanly. */
  flush?: boolean;
  bodyClassName?: string;
}

const ICON_TONES = {
  neutral: "bg-surface-recessed text-text-title",
  accent: "bg-brand-accent-soft text-foreground dark:text-brand-accent",
  success: "bg-success-soft text-success",
  warning: "bg-warning-soft text-warning",
  destructive: "bg-destructive-soft text-destructive",
  info: "bg-info-soft text-info",
} as const;

export function SectionCard({
  icon,
  iconTone = "neutral",
  title,
  description,
  badge,
  actions,
  footer,
  flush = false,
  className,
  bodyClassName,
  children,
  ...props
}: SectionCardProps) {
  const hasHeader = Boolean(title || description || actions || icon || badge);

  return (
    <section
      data-surface="card"
      className={cn(
        "overflow-hidden rounded-2xl bg-card text-card-foreground",
        className,
      )}
      {...props}
    >
      {hasHeader ? (
        <SectionHeader
          icon={icon}
          iconTone={iconTone}
          title={title}
          description={description}
          badge={badge}
          actions={actions}
        />
      ) : null}
      <div className={cn(flush ? undefined : "p-5", bodyClassName)}>
        {children}
      </div>
      {footer ? <SectionFooter>{footer}</SectionFooter> : null}
    </section>
  );
}

export interface SectionHeaderProps {
  icon?: React.ReactNode;
  iconTone?: keyof typeof ICON_TONES;
  title?: React.ReactNode;
  description?: React.ReactNode;
  badge?: React.ReactNode;
  actions?: React.ReactNode;
  className?: string;
}

export function SectionHeader({
  icon,
  iconTone = "neutral",
  title,
  description,
  badge,
  actions,
  className,
}: SectionHeaderProps) {
  return (
    <div
      className={cn(
        "flex flex-wrap items-start justify-between gap-3 border-b border-border-subtle px-5 py-4",
        className,
      )}
    >
      <div className="flex min-w-0 items-start gap-3">
        {icon ? (
          <span
            className={cn(
              "mt-0.5 flex size-9 shrink-0 items-center justify-center rounded-xl [&_svg]:size-[18px]",
              ICON_TONES[iconTone],
            )}
          >
            {icon}
          </span>
        ) : null}
        <div className="min-w-0 space-y-0.5">
          {title ? (
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-[15px] font-semibold tracking-tight text-text-heading">
                {title}
              </h2>
              {badge}
            </div>
          ) : null}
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
  );
}

export function SectionBody({
  className,
  ...props
}: React.HTMLAttributes<HTMLDivElement>) {
  return <div className={cn("p-5", className)} {...props} />;
}

export function SectionFooter({
  className,
  ...props
}: React.HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      className={cn(
        "flex flex-wrap items-center justify-between gap-3 border-t border-border-subtle px-5 py-3.5 text-xs text-text-secondary",
        className,
      )}
      {...props}
    />
  );
}
