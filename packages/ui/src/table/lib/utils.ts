import type {
  Column,
  ColumnFilter,
  Row,
  RowData,
  SortingState,
  Table,
} from "@tanstack/react-table";
import type * as React from "react";
import type { DataTableFeatures } from "./features";
import type {
  ColumnFilterItem,
  DataTableColumnMeta,
  FilterOperator,
  FilterVariant,
  JoinOperator,
  Option,
} from "./types";

export const DEFAULT_PAGE_SIZE = 25;
export const DEFAULT_PAGE_SIZE_OPTIONS = [10, 25, 50, 100] as const;

export const FILTER_OPERATORS: Record<FilterOperator, string> = {
  iLike: "ilike",
  notILike: "not.ilike",
  eq: "eq",
  ne: "neq",
  inArray: "in",
  notInArray: "not.in",
  isEmpty: "is.null",
  isNotEmpty: "not.is.null",
  lt: "lt",
  lte: "lte",
  gt: "gt",
  gte: "gte",
  isBetween: "between",
};

export interface OperatorOption {
  label: string;
  value: FilterOperator;
}

export const TEXT_OPERATORS: OperatorOption[] = [
  { label: "Contains", value: "iLike" },
  { label: "Does not contain", value: "notILike" },
  { label: "Is", value: "eq" },
  { label: "Is not", value: "ne" },
  { label: "Is empty", value: "isEmpty" },
  { label: "Is not empty", value: "isNotEmpty" },
];

export const NUMERIC_OPERATORS: OperatorOption[] = [
  { label: "Is", value: "eq" },
  { label: "Is not", value: "ne" },
  { label: "Is less than", value: "lt" },
  { label: "Is less than or equal to", value: "lte" },
  { label: "Is greater than", value: "gt" },
  { label: "Is greater than or equal to", value: "gte" },
  { label: "Is between", value: "isBetween" },
  { label: "Is empty", value: "isEmpty" },
  { label: "Is not empty", value: "isNotEmpty" },
];

export const DATE_OPERATORS: OperatorOption[] = [
  { label: "Is", value: "eq" },
  { label: "Is not", value: "ne" },
  { label: "Is before", value: "lt" },
  { label: "Is after", value: "gt" },
  { label: "Is on or before", value: "lte" },
  { label: "Is on or after", value: "gte" },
  { label: "Is between", value: "isBetween" },
  { label: "Is empty", value: "isEmpty" },
  { label: "Is not empty", value: "isNotEmpty" },
];

export const SELECT_OPERATORS: OperatorOption[] = [
  { label: "Is", value: "eq" },
  { label: "Is not", value: "ne" },
  { label: "Has any of", value: "inArray" },
  { label: "Has none of", value: "notInArray" },
  { label: "Is empty", value: "isEmpty" },
  { label: "Is not empty", value: "isNotEmpty" },
];

export const MULTI_SELECT_OPERATORS: OperatorOption[] = [
  { label: "Has any of", value: "inArray" },
  { label: "Has none of", value: "notInArray" },
  { label: "Is empty", value: "isEmpty" },
  { label: "Is not empty", value: "isNotEmpty" },
];

export const BOOLEAN_OPERATORS: OperatorOption[] = [
  { label: "Is", value: "eq" },
  { label: "Is not", value: "ne" },
];

export const JOIN_OPERATORS: readonly JoinOperator[] = ["and", "or"];

export function getFilterVariant(meta?: DataTableColumnMeta): FilterVariant {
  return meta?.variant ?? "text";
}

export function getFilterOperators(
  variant: FilterVariant,
  allowedOperators?: readonly FilterOperator[],
): OperatorOption[] {
  let list: OperatorOption[];
  switch (variant) {
    case "text":
      list = TEXT_OPERATORS;
      break;
    case "number":
    case "range":
      list = NUMERIC_OPERATORS;
      break;
    case "date":
    case "dateRange":
      list = DATE_OPERATORS;
      break;
    case "boolean":
      list = BOOLEAN_OPERATORS;
      break;
    case "select":
      list = SELECT_OPERATORS;
      break;
    case "multiSelect":
      list = MULTI_SELECT_OPERATORS;
      break;
    default:
      list = TEXT_OPERATORS;
  }

  if (allowedOperators && allowedOperators.length > 0) {
    const allowed = new Set(allowedOperators);
    const filtered = list.filter((item) => allowed.has(item.value));
    if (filtered.length > 0) return filtered;
  }

  return list;
}

export function getDefaultFilterOperator(
  variant: FilterVariant,
  allowedOperators?: readonly FilterOperator[],
): FilterOperator {
  const operators = getFilterOperators(variant, allowedOperators);
  return operators[0]?.value ?? (variant === "text" ? "iLike" : "eq");
}

export function getPlainFilterOperator(
  variant: FilterVariant,
  isList = false,
): FilterOperator {
  switch (variant) {
    case "text":
      return "iLike";
    case "number":
      return isList ? "isBetween" : "eq";
    case "range":
      return "isBetween";
    case "date":
      return isList ? "isBetween" : "eq";
    case "dateRange":
      return "isBetween";
    case "boolean":
      return "eq";
    case "select":
      return isList ? "inArray" : "eq";
    case "multiSelect":
      return "inArray";
    default:
      return "iLike";
  }
}

export function getIsValuelessOperator(operator: FilterOperator): boolean {
  return operator === "isEmpty" || operator === "isNotEmpty";
}

export function getIsPlainFilter(filter: ColumnFilterItem): boolean {
  return (
    filter.operator ===
    getPlainFilterOperator(filter.variant, Array.isArray(filter.value))
  );
}

export function getPlainFilterValue(filter: ColumnFilterItem): unknown {
  if (filter.variant === "range" || filter.variant === "dateRange") {
    return Array.isArray(filter.value) ? filter.value : [filter.value, ""];
  }
  if (filter.variant === "multiSelect") {
    return Array.isArray(filter.value)
      ? filter.value
      : filter.value
        ? [filter.value]
        : [];
  }
  return filter.value;
}

export function getIsActiveFilter(filter: ColumnFilterItem): boolean {
  if (getIsValuelessOperator(filter.operator)) return true;
  if (Array.isArray(filter.value)) {
    return filter.value.some((v) => v.trim() !== "");
  }
  return typeof filter.value === "string" && filter.value.trim() !== "";
}

export function getIsValidFilterValue(filter: ColumnFilterItem): boolean {
  if (getIsValuelessOperator(filter.operator)) return true;
  if (filter.operator === "isBetween") {
    return (
      Array.isArray(filter.value) &&
      filter.value.length === 2 &&
      filter.value.some((v) => v.trim() !== "")
    );
  }
  if (filter.operator === "inArray" || filter.operator === "notInArray") {
    return (
      Array.isArray(filter.value) &&
      filter.value.some((v) => v.trim() !== "")
    );
  }
  return typeof filter.value === "string" && filter.value.trim() !== "";
}

export function getActiveFilters(
  filters: ColumnFilterItem[],
): ColumnFilterItem[] {
  return filters.filter((f) => getIsActiveFilter(f) && getIsValidFilterValue(f));
}

let filterCounter = 0;

export function generateFilterId(columnId: string): string {
  filterCounter += 1;
  return `${columnId}-${Date.now().toString(36)}-${filterCounter}`;
}

export function normalizeColumnFilter(
  filter: Partial<ColumnFilterItem> & { id: string; value?: unknown },
  fallbackVariant: FilterVariant = "text",
): ColumnFilterItem {
  const variant = filter.variant ?? fallbackVariant;
  const rawValue = filter.value;

  let value: string | string[];
  if (Array.isArray(rawValue)) {
    value = rawValue.map((item) => (item == null ? "" : String(item)));
  } else if (rawValue == null) {
    value = "";
  } else {
    value = String(rawValue);
  }

  const operator =
    filter.operator ??
    getPlainFilterOperator(variant, Array.isArray(value));

  if (getIsValuelessOperator(operator)) {
    value = "";
  } else if (operator === "isBetween") {
    const arr = Array.isArray(value) ? value : [value, ""];
    value = [arr[0] ?? "", arr[1] ?? ""];
  } else if (operator === "inArray" || operator === "notInArray") {
    value = Array.isArray(value) ? value.filter(Boolean) : value ? [value] : [];
  } else if (Array.isArray(value)) {
    value = value[0] ?? "";
  }

  return {
    id: filter.id,
    value,
    variant,
    operator,
    filterId: filter.filterId ?? generateFilterId(filter.id),
  };
}

export function asFilterItems(filters: ColumnFilter[]): ColumnFilterItem[] {
  return filters as unknown as ColumnFilterItem[];
}

export function getColumnSelectOptions(meta?: DataTableColumnMeta): Option[] {
  if (meta?.options && meta.options.length > 0) return meta.options;
  if (meta?.variant === "boolean") {
    return [
      { label: "True", value: "true" },
      { label: "False", value: "false" },
    ];
  }
  return [];
}

/**
 * Strict UTC date helpers (D34):
 * Never use local browser midnight; all calendar dates map to UTC 00:00:00.000Z.
 */
export function toUtcDayTimestamp(date: Date | undefined): string {
  if (!date || Number.isNaN(date.getTime())) return "";
  return String(
    Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate()),
  );
}

export function fromUtcDayTimestamp(
  value: string | number | undefined | null,
): Date | undefined {
  if (value === undefined || value === null || value === "") return undefined;

  if (typeof value === "number") {
    if (!Number.isFinite(value)) return undefined;
    const d = new Date(value);
    return Number.isNaN(d.getTime()) ? undefined : d;
  }

  const trimmed = value.trim();
  if (!trimmed) return undefined;

  if (/^-?\d+$/.test(trimmed)) {
    const ms = Number(trimmed);
    if (!Number.isFinite(ms)) return undefined;
    const d = new Date(ms);
    return Number.isNaN(d.getTime()) ? undefined : d;
  }

  const isoDateOnly = /^(\d{4})-(\d{2})-(\d{2})$/.exec(trimmed);
  if (isoDateOnly) {
    const y = Number(isoDateOnly[1]);
    const m = Number(isoDateOnly[2]) - 1;
    const day = Number(isoDateOnly[3]);
    return new Date(Date.UTC(y, m, day));
  }

  const parsed = new Date(trimmed);
  return Number.isNaN(parsed.getTime()) ? undefined : parsed;
}

export function getUtcDayBounds(
  value: string | number | Date | undefined | null,
): [number, number] | null {
  const date =
    value instanceof Date ? value : fromUtcDayTimestamp(value);
  if (!date || Number.isNaN(date.getTime())) return null;
  const start = Date.UTC(
    date.getUTCFullYear(),
    date.getUTCMonth(),
    date.getUTCDate(),
    0,
    0,
    0,
    0,
  );
  const end = Date.UTC(
    date.getUTCFullYear(),
    date.getUTCMonth(),
    date.getUTCDate(),
    23,
    59,
    59,
    999,
  );
  return [start, end];
}

export function formatUtcDate(
  date: Date | string | number | undefined | null,
  opts: Intl.DateTimeFormatOptions = {},
): string {
  if (date === undefined || date === null || date === "") return "";
  const resolved = date instanceof Date ? date : fromUtcDayTimestamp(date);
  if (!resolved || Number.isNaN(resolved.getTime())) return "";

  try {
    return new Intl.DateTimeFormat("en-US", {
      month: opts.month ?? "short",
      day: opts.day ?? "numeric",
      year: opts.year ?? "numeric",
      timeZone: "UTC",
      ...opts,
    }).format(resolved);
  } catch {
    return "";
  }
}

export function getColumnSizingStyle<TData extends RowData>(
  table: Table<DataTableFeatures, TData>,
): React.CSSProperties {
  const headers = table.getFlatHeaders();
  const styles: Record<string, string> = {};

  for (const header of headers) {
    styles[`--header-${header.id}-size`] = `${header.getSize()}px`;
    styles[`--col-${header.column.id}-size`] = `${header.column.getSize()}px`;
  }

  return styles as React.CSSProperties;
}

export function getIsColumnPinned<TData extends RowData>(
  column: Column<DataTableFeatures, TData>,
): "start" | "end" | false {
  return column.getIsPinned();
}

export function getColumnPinningStyle<TData extends RowData>({
  column,
  withBorder = false,
}: {
  column: Column<DataTableFeatures, TData>;
  withBorder?: boolean;
}): React.CSSProperties {
  const isPinned = column.getIsPinned();
  const isLastStartPinnedColumn =
    isPinned === "start" && column.getIsLastColumn("start");
  const isFirstEndPinnedColumn =
    isPinned === "end" && column.getIsFirstColumn("end");

  return {
    boxShadow: withBorder
      ? isLastStartPinnedColumn
        ? "-4px 0 4px -4px var(--border) inset"
        : isFirstEndPinnedColumn
          ? "4px 0 4px -4px var(--border) inset"
          : undefined
      : undefined,
    insetInlineStart:
      isPinned === "start" ? `${column.getStart("start")}px` : undefined,
    insetInlineEnd:
      isPinned === "end" ? `${column.getAfter("end")}px` : undefined,
    opacity: isPinned ? 0.97 : 1,
    position: isPinned ? "sticky" : "relative",
    width: `var(--col-${column.id}-size)`,
    zIndex: isPinned ? 1 : undefined,
  };
}

export function getAriaSort(
  sorting: SortingState,
  columnId: string,
): "ascending" | "descending" | "none" | undefined {
  const item = sorting.find((entry) => entry.id === columnId);
  if (!item) return undefined;
  return item.desc ? "descending" : "ascending";
}

export function getVisibleSelectedRows<TData extends RowData>(
  table: Table<DataTableFeatures, TData>,
): Row<DataTableFeatures, TData>[] {
  return table
    .getRowModel()
    .rows.filter((row) => row.getIsSelected());
}
