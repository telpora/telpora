import * as React from "react";
import { cn } from "../lib/cn";
import { CopyButton } from "./copy-button";

export interface KeyValueItem {
  label: React.ReactNode;
  value: React.ReactNode;
  copyValue?: string;
  mono?: boolean;
}

export interface KeyValueListProps {
  items: KeyValueItem[];
  variant?: "card" | "nested" | "flush";
  className?: string;
}

const VARIANT_CLASSES = {
  card: "rounded-2xl bg-card",
  nested: "rounded-xl bg-card-nested",
  flush: "bg-transparent",
} as const;

export function KeyValueList({
  items,
  variant = "card",
  className,
}: KeyValueListProps) {
  return (
    <dl
      className={cn(
        "divide-y divide-border-subtle",
        VARIANT_CLASSES[variant],
        className,
      )}
    >
      {items.map((item, idx) => (
        <div
          key={idx}
          className={cn(
            "flex flex-col gap-1 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-4",
            variant === "flush" ? "px-0" : "px-4",
          )}
        >
          <dt className="shrink-0 text-xs font-medium text-text-muted">
            {item.label}
          </dt>
          <dd className="flex min-w-0 items-center gap-1.5 text-[13.5px] text-text-title">
            <span className={cn("truncate", item.mono && "font-mono text-xs")}>
              {item.value}
            </span>
            {item.copyValue ? <CopyButton value={item.copyValue} /> : null}
          </dd>
        </div>
      ))}
    </dl>
  );
}
