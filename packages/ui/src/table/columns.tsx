import {
  ArrowSquareOutIcon,
  CaretRightIcon,
  CheckIcon,
  CopyIcon,
} from "@phosphor-icons/react";
import type { ColumnDef, RowData } from "@tanstack/react-table";
import * as React from "react";
import { toast } from "sonner";
import { StatusBadge, type StatusTone } from "../common/status-badge";
import { writeClipboardText } from "../lib/clipboard";
import { cn } from "../lib/cn";
import { Badge } from "../primitives/badge";
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "../primitives/tooltip";
import { DataTableColumnHeader } from "./data-table-column-header";
import type { DataTableFeatures } from "./lib/features";
import {
  formatBytes,
  formatCompact,
  formatDuration,
  formatMoney,
  formatNumber,
  formatPercent,
  formatRelativeTime,
  formatUtcDateTime,
} from "./lib/formatters";
import type { CellTooltipFn, DataTableColumnMeta } from "./lib/types";
import { formatUtcDate } from "./lib/utils";

export type BadgeTone = "success" | "warning" | "danger" | "info" | "neutral";

const BADGE_TONE_CLASSES: Record<BadgeTone, string> = {
  success: "border-success/25 bg-success-soft text-success",
  warning: "border-warning/25 bg-warning-soft text-warning",
  danger: "border-destructive/25 bg-destructive-soft text-destructive",
  info: "border-info/25 bg-info-soft text-info",
  neutral: "border-border bg-muted text-text-muted",
};

const BADGE_DOT_CLASSES: Record<BadgeTone, string> = {
  success: "bg-success",
  warning: "bg-warning",
  danger: "bg-destructive",
  info: "bg-info",
  neutral: "bg-text-muted",
};

export interface BaseColumnOptions<TRow extends RowData = RowData> {
  header?: string;
  size?: number;
  align?: "left" | "center" | "right";
  copyable?: boolean;
  fallback?: string;
  className?: string;
  tooltip?: boolean | CellTooltipFn<TRow>;
  meta?: Partial<DataTableColumnMeta>;
  enableSorting?: boolean;
  enableHiding?: boolean;
  enableColumnFilter?: boolean;
  cell?: (context: {
    row: { original: TRow };
    getValue: () => unknown;
  }) => React.ReactNode;
}

function buildCellTooltip<TRow extends RowData>(
  tooltip: BaseColumnOptions<TRow>["tooltip"],
  metaTooltip: DataTableColumnMeta["cellTooltip"],
): DataTableColumnMeta["cellTooltip"] {
  if (tooltip === undefined) return metaTooltip;
  if (typeof tooltip === "boolean") return tooltip;
  return (row, value) => tooltip(row as TRow, value);
}

export interface StatusItemConfig {
  tone: StatusTone;
  label?: string;
  pulse?: boolean;
}

export interface ProgressToneThresholds {
  warning?: number;
  danger?: number;
}

export interface BadgeItemConfig {
  label?: string;
  tone?: BadgeTone;
  icon?: React.ComponentType<React.ComponentProps<"svg">>;
  dot?: boolean;
  pulse?: boolean;
}

function CopyableCell({
  value,
  children,
}: {
  value: string;
  children: React.ReactNode;
}) {
  const [copied, setCopied] = React.useState(false);

  const onCopy = (e: React.MouseEvent) => {
    e.stopPropagation();
    void writeClipboardText(value);
    setCopied(true);
    toast.success("Copied to clipboard");
    setTimeout(() => setCopied(false), 1800);
  };

  return (
    <div className="group/copy flex min-w-0 items-center gap-1.5">
      <span className="truncate">{children}</span>
      <button
        type="button"
        onClick={onCopy}
        className="shrink-0 cursor-pointer rounded p-0.5 text-text-muted opacity-0 transition-opacity group-hover/copy:opacity-100 hover:bg-surface-hover hover:text-foreground"
        aria-label="Copy value"
      >
        {copied ? (
          <CheckIcon className="size-3 text-success" />
        ) : (
          <CopyIcon className="size-3" />
        )}
      </button>
    </div>
  );
}

export function createColumnBuilder<TRow extends RowData = RowData>() {
  function makeHeader(id: string, customHeader?: string) {
    return ({ column }: { column: Parameters<typeof DataTableColumnHeader<TRow, unknown>>[0]["column"] }) => (
      <DataTableColumnHeader
        column={column}
        label={customHeader ?? column.columnDef.meta?.label ?? id}
      />
    );
  }

  return {
    expand(options: { size?: number } = {}): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: "expand",
        size: options.size ?? 36,
        enableHiding: false,
        enableSorting: false,
        header: () => <span className="sr-only">Expand</span>,
        cell: ({ row }) => (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              row.toggleExpanded();
            }}
            className="flex size-6 cursor-pointer items-center justify-center rounded text-text-muted transition-transform hover:bg-surface-hover hover:text-foreground"
            aria-label={row.getIsExpanded() ? "Collapse row" : "Expand row"}
          >
            <CaretRightIcon
              className={cn(
                "size-3.5 transition-transform duration-150",
                row.getIsExpanded() && "rotate-90 text-foreground",
              )}
            />
          </button>
        ),
      };
    },

    text<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & {
        id?: string;
        accessor?: (row: TRow) => unknown;
        bold?: boolean;
        mono?: boolean;
        truncate?: boolean;
        description?: (row: TRow) => React.ReactNode;
      } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      const colId = options.id ?? key;
      return {
        id: colId,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(colId, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          const row = info.row.original;
          const raw = options.accessor ? options.accessor(row) : info.getValue();
          if (raw === null || raw === undefined || raw === "") {
            return <span className="text-text-muted">{options.fallback ?? "—"}</span>;
          }
          const text = String(raw);
          const desc = options.description?.(row);
          const content = (
            <div className={cn("flex min-w-0 flex-col", options.className)}>
              <span
                className={cn(
                  options.bold && "font-medium text-text-heading",
                  options.mono && "font-mono text-xs",
                  options.truncate !== false && "truncate",
                )}
              >
                {text}
              </span>
              {desc && (
                <span className="truncate text-xs text-text-muted">{desc}</span>
              )}
            </div>
          );
          return options.copyable ? (
            <CopyableCell value={text}>{content}</CopyableCell>
          ) : (
            content
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "left",
          ...options.meta,
          cellTooltip: buildCellTooltip(
            options.tooltip,
            options.meta?.cellTooltip,
          ),
        },
      };
    },

    number<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & {
        decimals?: number;
        prefix?: string;
        suffix?: string;
      } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          return (
            <span className={cn("font-mono text-xs tabular-nums", options.className)}>
              {formatNumber(info.getValue() as number | string | null, options)}
            </span>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "right",
          format: "number",
          ...options.meta,
        },
      };
    },

    money<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & {
        currency?: string;
        minor?: boolean;
      } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          return (
            <span className={cn("font-mono text-xs font-medium tabular-nums", options.className)}>
              {formatMoney(info.getValue() as number | string | null, options)}
            </span>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "right",
          format: "money",
          ...options.meta,
        },
      };
    },

    bytes<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & { binary?: boolean } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          return (
            <span className={cn("font-mono text-xs tabular-nums", options.className)}>
              {formatBytes(info.getValue() as number | string | null, options)}
            </span>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "right",
          format: "bytes",
          ...options.meta,
        },
      };
    },

    percent<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & {
        fromFraction?: boolean;
        decimals?: number;
      } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          return (
            <span className={cn("font-mono text-xs tabular-nums", options.className)}>
              {formatPercent(info.getValue() as number | string | null, options)}
            </span>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "right",
          format: "percent",
          ...options.meta,
        },
      };
    },

    compact<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          return (
            <span className={cn("font-mono text-xs tabular-nums", options.className)}>
              {formatCompact(info.getValue() as number | string | null)}
            </span>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "right",
          format: "compact",
          ...options.meta,
        },
      };
    },

    duration<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & { unit?: "s" | "ms" | "min" } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          return (
            <span className={cn("font-mono text-xs tabular-nums", options.className)}>
              {formatDuration(info.getValue() as number | string | null, options)}
            </span>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "right",
          format: "duration",
          ...options.meta,
        },
      };
    },

    date<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & { relative?: boolean } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          const raw = info.getValue() as string | number | Date | null;
          if (!raw) return <span className="text-text-muted">—</span>;
          const exact = formatUtcDate(raw);
          if (!options.relative) {
            return <span className="text-xs tabular-nums">{exact}</span>;
          }
          return (
            <TooltipProvider>
              <Tooltip>
                <TooltipTrigger
                  render={
                    <span className="cursor-help text-xs underline decoration-border underline-offset-4" />
                  }
                >
                  {formatRelativeTime(raw)}
                </TooltipTrigger>
                <TooltipContent side="top">{exact} UTC</TooltipContent>
              </Tooltip>
            </TooltipProvider>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "left",
          format: "date",
          ...options.meta,
        },
      };
    },

    datetime<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & { relative?: boolean } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          const raw = info.getValue() as string | number | Date | null;
          if (!raw) return <span className="text-text-muted">—</span>;
          const exact = formatUtcDateTime(raw);
          if (!options.relative) {
            return <span className="font-mono text-xs tabular-nums">{exact}</span>;
          }
          return (
            <TooltipProvider>
              <Tooltip>
                <TooltipTrigger
                  render={
                    <span className="cursor-help text-xs underline decoration-border underline-offset-4" />
                  }
                >
                  {formatRelativeTime(raw)}
                </TooltipTrigger>
                <TooltipContent side="top">{exact}</TooltipContent>
              </Tooltip>
            </TooltipProvider>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "left",
          format: "datetime",
          ...options.meta,
        },
      };
    },

    badge<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & {
        id?: string;
        accessor?: (row: TRow) => unknown;
        map?: Record<string, BadgeItemConfig>;
        tone?: BadgeTone;
      } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      const colId = options.id ?? key;
      return {
        id: colId,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(colId, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          const raw = options.accessor
            ? options.accessor(info.row.original)
            : info.getValue();
          if (raw === null || raw === undefined || raw === "") {
            return <span className="text-text-muted">{options.fallback ?? "—"}</span>;
          }
          const val = String(raw);
          const cfg = options.map?.[val];
          const tone = cfg?.tone ?? options.tone ?? "neutral";
          const Icon = cfg?.icon;
          const label = cfg?.label ?? val.replace(/[_-]+/g, " ");

          return (
            <Badge
              variant="outline"
              className={cn(
                "gap-1.5 capitalize",
                BADGE_TONE_CLASSES[tone],
                options.className,
              )}
            >
              {(cfg?.dot || cfg?.pulse) && (
                <span className="relative flex size-1.5 shrink-0">
                  {cfg.pulse && (
                    <span
                      className={cn(
                        "absolute inline-flex size-full animate-ping rounded-full opacity-75",
                        BADGE_DOT_CLASSES[tone],
                      )}
                    />
                  )}
                  <span
                    className={cn(
                      "relative inline-flex size-1.5 rounded-full",
                      BADGE_DOT_CLASSES[tone],
                    )}
                  />
                </span>
              )}
              {Icon && <Icon className="size-3 shrink-0" />}
              <span>{label}</span>
            </Badge>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "left",
          ...options.meta,
          cellTooltip: buildCellTooltip(
            options.tooltip,
            options.meta?.cellTooltip,
          ),
        },
      };
    },

    boolean<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & {
        trueLabel?: string;
        falseLabel?: string;
      } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          const val = Boolean(info.getValue());
          return (
            <Badge
              variant="outline"
              className={val ? BADGE_TONE_CLASSES.success : BADGE_TONE_CLASSES.neutral}
            >
              {val ? (options.trueLabel ?? "Yes") : (options.falseLabel ?? "No")}
            </Badge>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "left",
          ...options.meta,
          cellTooltip: buildCellTooltip(
            options.tooltip,
            options.meta?.cellTooltip,
          ),
        },
      };
    },

    url<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & {
        href?: (row: TRow, value: string) => string;
      } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          const raw = info.getValue();
          if (!raw) return <span className="text-text-muted">—</span>;
          const text = String(raw);
          const href = options.href
            ? options.href(info.row.original, text)
            : /^https?:\/\//i.test(text)
              ? text
              : `https://${text}`;
          return (
            <a
              href={href}
              target="_blank"
              rel="noopener noreferrer"
              onClick={(e) => e.stopPropagation()}
              className="inline-flex items-center gap-1 font-mono text-xs text-text-heading underline-offset-4 hover:underline"
            >
              <span className="truncate">{text}</span>
              <ArrowSquareOutIcon className="size-3 shrink-0 text-text-muted" />
            </a>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "left",
          ...options.meta,
          cellTooltip: buildCellTooltip(
            options.tooltip,
            options.meta?.cellTooltip,
          ),
        },
      };
    },

    status<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & {
        map?: Record<string, StatusItemConfig>;
        tone?: (value: string, row: TRow) => StatusTone;
        pulse?: boolean | ((value: string, row: TRow) => boolean);
        fallbackTone?: StatusTone;
      } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          const raw = info.getValue();
          if (raw == null || raw === "") {
            return (
              <span className="text-text-muted">{options.fallback ?? "—"}</span>
            );
          }
          const value = String(raw);
          const mapped = options.map?.[value];
          const status =
            mapped?.tone ??
            options.tone?.(value, info.row.original) ??
            options.fallbackTone ??
            "inactive";
          const label = mapped?.label ?? value.replace(/_/g, " ");
          const shouldPulse =
            mapped?.pulse ??
            (typeof options.pulse === "function"
              ? options.pulse(value, info.row.original)
              : Boolean(options.pulse));

          return (
            <StatusBadge status={status} label={label} pulse={shouldPulse} />
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "left",
          ...options.meta,
          cellTooltip: buildCellTooltip(
            options.tooltip,
            options.meta?.cellTooltip,
          ),
        },
      };
    },

    progress<K extends (keyof TRow & string) | (string & {})>(
      key: K,
      options: BaseColumnOptions<TRow> & {
        max?: number | ((row: TRow) => number);
        showLabel?: boolean;
        label?: (value: number, max: number, pct: number, row: TRow) => string;
        thresholds?: ProgressToneThresholds;
      } = {},
    ): ColumnDef<DataTableFeatures, TRow> {
      const warningAt = options.thresholds?.warning ?? 75;
      const dangerAt = options.thresholds?.danger ?? 90;

      return {
        id: key,
        accessorKey: key as keyof TRow & string,
        header: makeHeader(key, options.header),
        size: options.size,
        enableSorting: options.enableSorting,
        enableHiding: options.enableHiding,
        enableColumnFilter: options.enableColumnFilter,
        cell: (info) => {
          if (options.cell) return options.cell(info);
          const raw = Number(info.getValue() ?? 0);
          const max =
            typeof options.max === "function"
              ? options.max(info.row.original)
              : (options.max ?? 100);
          const value = Number.isFinite(raw) ? raw : 0;
          const pct =
            max > 0 ? Math.min(100, Math.max(0, Math.round((value / max) * 100))) : 0;

          const barTone =
            pct >= dangerAt
              ? "bg-destructive"
              : pct >= warningAt
                ? "bg-warning"
                : "bg-success";

          const textLabel = options.label
            ? options.label(value, max, pct, info.row.original)
            : max > 0
              ? `${value} / ${max}`
              : `${value}`;

          return (
            <div className="flex min-w-28 flex-col gap-1">
              {(options.showLabel ?? true) && (
                <div className="flex items-center justify-between gap-2 font-mono text-[11px] tabular-nums">
                  <span className="text-text-secondary">{textLabel}</span>
                  <span className="text-text-muted">{pct}%</span>
                </div>
              )}
              <div
                role="progressbar"
                aria-valuenow={pct}
                aria-valuemin={0}
                aria-valuemax={100}
                className="h-1.5 w-full overflow-hidden rounded-full bg-surface-recessed"
              >
                <div
                  className={cn("h-full rounded-full transition-all", barTone)}
                  style={{ width: `${pct}%` }}
                />
              </div>
            </div>
          );
        },
        meta: {
          label: options.header,
          align: options.align ?? "left",
          ...options.meta,
          cellTooltip: buildCellTooltip(
            options.tooltip,
            options.meta?.cellTooltip,
          ),
        },
      };
    },
  };
}

export type ColumnBuilder<TRow extends RowData = RowData> = ReturnType<
  typeof createColumnBuilder<TRow>
>;
