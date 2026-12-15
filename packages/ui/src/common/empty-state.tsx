import * as React from "react";
import { MagnifyingGlassIcon } from "@phosphor-icons/react";
import { cn } from "../lib/cn";
import { FeatureIllustration, type IllustrationName } from "./illustration";

export interface EmptyStateProps {
  icon?: React.ReactNode;
  illustration?: React.ReactNode;
  illustrationName?: IllustrationName;
  /** When true, renders a quiet muted search utility icon instead of brand illustration (Openship rule). */
  filtered?: boolean;
  compact?: boolean;
  title: React.ReactNode;
  description?: React.ReactNode;
  action?: React.ReactNode;
  className?: string;
}

export function EmptyState({
  icon,
  illustration,
  illustrationName,
  filtered = false,
  compact = false,
  title,
  description,
  action,
  className,
}: EmptyStateProps) {
  return (
    <div
      className={cn(
        "flex flex-col items-center justify-center gap-3.5 rounded-2xl bg-card text-center",
        compact ? "px-5 py-8" : "px-6 py-12",
        className,
      )}
    >
      {filtered ? (
        <div className="flex size-11 items-center justify-center rounded-2xl bg-surface-recessed text-text-muted">
          <MagnifyingGlassIcon size={20} weight="duotone" />
        </div>
      ) : illustration ? (
        illustration
      ) : illustrationName ? (
        <FeatureIllustration name={illustrationName} size={compact ? "md" : "lg"} />
      ) : icon ? (
        <div className="flex size-11 items-center justify-center rounded-2xl bg-surface-recessed text-foreground dark:text-brand-accent [&_svg]:size-5">
          {icon}
        </div>
      ) : (
        <FeatureIllustration name="welcome" size={compact ? "md" : "lg"} />
      )}
      <div className="space-y-1">
        <h3 className="text-[14.5px] font-semibold tracking-tight text-text-heading">
          {title}
        </h3>
        {description ? (
          <p className="max-w-md text-xs leading-relaxed text-text-secondary">
            {description}
          </p>
        ) : null}
      </div>
      {action ? <div className="mt-1 flex flex-wrap items-center justify-center gap-2">{action}</div> : null}
    </div>
  );
}
