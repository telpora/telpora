import { cn } from "../lib/cn";

export interface FilterGroupItem {
  id: string;
  label: string;
  count?: number;
}

export interface FilterGroupProps {
  items: FilterGroupItem[];
  value: string;
  onValueChange: (next: string) => void;
  ariaLabel?: string;
  className?: string;
}

/**
 * Compact horizontally scrollable pill filter strip (used for Tunnel Scope pills
 * and Chrome DevTools resource type filters in the Inspector).
 */
export function FilterGroup({
  items,
  value,
  onValueChange,
  ariaLabel = "Filter options",
  className,
}: FilterGroupProps) {
  return (
    <div
      role="tablist"
      aria-label={ariaLabel}
      className={cn(
        "flex items-center gap-1 overflow-x-auto py-0.5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden",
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
              "inline-flex shrink-0 items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-colors",
              active
                ? "bg-foreground/[0.09] text-foreground dark:bg-brand-accent/18 dark:text-brand-accent"
                : "text-muted-foreground hover:bg-foreground/[0.04] hover:text-foreground",
            )}
          >
            <span>{item.label}</span>
            {item.count !== undefined ? (
              <span className="font-mono text-[10px] opacity-70 tabular-nums">
                {item.count}
              </span>
            ) : null}
          </button>
        );
      })}
    </div>
  );
}
