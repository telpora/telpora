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
  { container: string; iconBg: string; titleColor: string; icon: React.ReactNode }
> = {
  info: {
    container: "bg-card-nested text-foreground",
    iconBg: "bg-info-soft text-info",
    titleColor: "text-text-heading",
    icon: <InfoIcon size={16} weight="duotone" />,
  },
  success: {
    container: "bg-success-soft text-foreground",
    iconBg: "bg-success/15 text-success",
    titleColor: "text-text-heading",
    icon: <CheckCircleIcon size={16} weight="duotone" />,
  },
  warning: {
    container: "bg-warning-soft text-foreground",
    iconBg: "bg-warning/15 text-warning",
    titleColor: "text-text-heading",
    icon: <WarningIcon size={16} weight="duotone" />,
  },
  destructive: {
    container: "bg-destructive-soft text-foreground",
    iconBg: "bg-destructive/15 text-destructive",
    titleColor: "text-destructive",
    icon: <WarningCircleIcon size={16} weight="duotone" />,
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
  const { container, iconBg, titleColor, icon } = VARIANT_MAP[variant];

  return (
    <div
      role={variant === "destructive" ? "alert" : "status"}
      className={cn(
        "flex items-start gap-3 rounded-2xl px-4 py-3.5 text-xs",
        container,
        className,
      )}
    >
      <span
        className={cn(
          "mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg",
          iconBg,
        )}
      >
        {icon}
      </span>
      <div className="min-w-0 flex-1 space-y-0.5">
        {title ? <div className={cn("text-[13.5px] font-semibold", titleColor)}>{title}</div> : null}
        {description ? (
          <div className="text-xs leading-relaxed text-text-body">{description}</div>
        ) : null}
      </div>
      {action ? <div className="shrink-0 self-center">{action}</div> : null}
    </div>
  );
}
