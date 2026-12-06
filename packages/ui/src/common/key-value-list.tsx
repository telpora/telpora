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
  className?: string;
}

export function KeyValueList({ items, className }: KeyValueListProps) {
  return (
    <dl
      className={cn(
        "divide-y divide-border rounded-2xl border border-border bg-card",
        className,
      )}
    >
      {items.map((item, idx) => (
        <div
          key={idx}
          className="flex flex-col gap-1 px-4 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-4"
        >
          <dt className="shrink-0 text-xs font-medium text-muted-foreground">
            {item.label}
          </dt>
          <dd className="flex min-w-0 items-center gap-1.5 text-sm text-card-foreground">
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
