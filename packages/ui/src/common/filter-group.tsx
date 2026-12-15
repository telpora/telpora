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
 * Compact horizontally scrollable pill filter strip.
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
        "flex items-center gap-1.5 overflow-x-auto py-0.5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden",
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
              "inline-flex shrink-0 items-center gap-1.5 rounded-xl px-3 py-1.5 text-xs font-medium transition-colors",
              active
                ? "bg-primary text-primary-foreground"
                : "bg-card text-text-secondary hover:bg-surface-hover hover:text-foreground",
            )}
          >
            <span>{item.label}</span>
            {item.count !== undefined ? (
              <span
                className={cn(
                  "font-mono text-[11px] tabular-nums",
                  active ? "opacity-80" : "text-text-hint",
                )}
              >
                {item.count}
              </span>
            ) : null}
          </button>
        );
      })}
    </div>
  );
}
