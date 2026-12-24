import { cn } from "../lib/cn";
import type { DataTablePreset } from "./lib/types";

interface DataTablePresetsProps {
  presets: DataTablePreset[];
  activePreset: string | null;
  onSelectPreset: (presetId: string | null) => void;
  allLabel?: string;
  totalCount?: number;
  className?: string;
}

export function DataTablePresets({
  presets,
  activePreset,
  onSelectPreset,
  allLabel = "All",
  totalCount,
  className,
}: DataTablePresetsProps) {
  if (!presets || presets.length === 0) return null;

  return (
    <div
      data-slot="data-table-presets"
      className={cn("flex flex-wrap items-center gap-1.5 pb-1", className)}
    >
      <button
        type="button"
        onClick={() => onSelectPreset(null)}
        className={cn(
          "inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-colors",
          activePreset === null
            ? "bg-primary text-primary-foreground shadow-xs"
            : "bg-muted text-text-muted hover:bg-surface-hover hover:text-foreground",
        )}
      >
        <span>{allLabel}</span>
        {totalCount !== undefined && (
          <span
            className={cn(
              "rounded-full px-1.5 py-0.5 font-mono text-[10px] tabular-nums",
              activePreset === null
                ? "bg-primary-foreground/20 text-primary-foreground"
                : "bg-background text-text-muted",
            )}
          >
            {totalCount.toLocaleString()}
          </span>
        )}
      </button>
      {presets.map((preset) => {
        const Icon = preset.icon;
        const isActive = activePreset === preset.id;
        return (
          <button
            key={preset.id}
            type="button"
            onClick={() => onSelectPreset(preset.id)}
            className={cn(
              "inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-colors",
              isActive
                ? "bg-primary text-primary-foreground shadow-xs"
                : "bg-muted text-text-muted hover:bg-surface-hover hover:text-foreground",
            )}
          >
            {Icon && <Icon className="size-3.5" />}
            <span>{preset.label}</span>
            {preset.count !== undefined && (
              <span
                className={cn(
                  "rounded-full px-1.5 py-0.5 font-mono text-[10px] tabular-nums",
                  isActive
                    ? "bg-primary-foreground/20 text-primary-foreground"
                    : "bg-background text-text-muted",
                )}
              >
                {preset.count.toLocaleString()}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}
