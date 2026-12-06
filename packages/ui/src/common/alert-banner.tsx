import * as React from "react";
import {
  CheckCircleIcon,
  InfoIcon,
  WarningCircleIcon,
  WarningIcon,
} from "@phosphor-icons/react";
import { cn } from "../lib/cn";

export type AlertVariant = "info" | "success" | "warning" | "destructive";

const VARIANT_MAP: Record<
  AlertVariant,
  { container: string; icon: React.ReactNode }
> = {
  info: {
    container: "border-border bg-card text-card-foreground",
    icon: <InfoIcon size={18} weight="duotone" className="text-muted-foreground" />,
  },
  success: {
    container: "border-success/25 bg-success/10 text-foreground",
    icon: <CheckCircleIcon size={18} weight="duotone" className="text-success" />,
  },
  warning: {
    container: "border-warning/25 bg-warning/10 text-foreground",
    icon: <WarningIcon size={18} weight="duotone" className="text-warning" />,
  },
  destructive: {
    container: "border-destructive/25 bg-destructive/10 text-foreground",
    icon: (
      <WarningCircleIcon size={18} weight="duotone" className="text-destructive" />
    ),
  },
};

export interface AlertBannerProps {
  variant?: AlertVariant;
  title?: React.ReactNode;
  description?: React.ReactNode;
  action?: React.ReactNode;
  className?: string;
}

export function AlertBanner({
  variant = "info",
  title,
  description,
  action,
  className,
}: AlertBannerProps) {
  const { container, icon } = VARIANT_MAP[variant];

  return (
    <div
      role={variant === "destructive" ? "alert" : "status"}
      className={cn(
        "flex items-start gap-3 rounded-2xl border px-4 py-3 text-sm",
        container,
        className,
      )}
    >
      <span className="mt-0.5 shrink-0">{icon}</span>
      <div className="min-w-0 flex-1 space-y-0.5">
        {title ? <div className="font-medium">{title}</div> : null}
        {description ? (
          <div className="text-xs text-muted-foreground">{description}</div>
        ) : null}
      </div>
      {action ? <div className="shrink-0">{action}</div> : null}
    </div>
  );
}
