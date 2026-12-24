import type {
  FilterFn,
  Row,
  RowData,
  RowModel,
  Table,
  TableFeatures,
} from "@tanstack/react-table";
import type { ColumnFilterItem, FilterOperator, JoinOperator } from "./types";
import {
  asFilterItems,
  getActiveFilters,
  getIsValuelessOperator,
  getUtcDayBounds,
} from "./utils";

function isEmptyValue(value: unknown): boolean {
  if (value === null || value === undefined) return true;
  if (typeof value === "string") return value.trim() === "";
  if (Array.isArray(value)) return value.length === 0;
  return false;
}

function toNumeric(value: unknown): number | null {
  if (typeof value === "number") return Number.isFinite(value) ? value : null;
  if (typeof value === "string" && value.trim() !== "") {
    const n = Number(value);
    return Number.isFinite(n) ? n : null;
  }
  return null;
}

function toUtcTimestampMs(value: unknown): number | null {
  if (value instanceof Date) {
    const ms = value.getTime();
    return Number.isNaN(ms) ? null : ms;
  }
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (typeof value === "string" && value.trim() !== "") {
    const bounds = getUtcDayBounds(value);
    if (/^\d{4}-\d{2}-\d{2}$/.test(value.trim()) && bounds) {
      return bounds[0];
    }
    const parsed = new Date(value);
    return Number.isNaN(parsed.getTime()) ? null : parsed.getTime();
  }
  return null;
}

export function matchesColumnFilter(
  cellValue: unknown,
  filter: ColumnFilterItem,
): boolean {
  const { operator, variant, value } = filter;

  if (operator === "isEmpty") return isEmptyValue(cellValue);
  if (operator === "isNotEmpty") return !isEmptyValue(cellValue);

  if (getIsValuelessOperator(operator)) return true;

  if (variant === "date" || variant === "dateRange") {
    return matchesDateFilter(cellValue, operator, value);
  }

  if (variant === "number" || variant === "range") {
    return matchesNumericFilter(cellValue, operator, value);
  }

  if (variant === "boolean") {
    const target = String(value).toLowerCase() === "true";
    const actual =
      typeof cellValue === "boolean"
        ? cellValue
        : String(cellValue).toLowerCase() === "true";
    return operator === "ne" ? actual !== target : actual === target;
  }

  return matchesTextOrSelectFilter(cellValue, operator, value);
}

function matchesDateFilter(
  cellValue: unknown,
  operator: FilterOperator,
  filterValue: string | string[],
): boolean {
  const actualMs = toUtcTimestampMs(cellValue);
  if (actualMs === null) return false;

  if (operator === "isBetween") {
    const [rawStart, rawEnd] = Array.isArray(filterValue)
      ? filterValue
      : [filterValue, ""];
    const startBounds = getUtcDayBounds(rawStart);
    const endBounds = getUtcDayBounds(rawEnd);
    if (startBounds && endBounds) {
      return actualMs >= startBounds[0] && actualMs <= endBounds[1];
    }
    if (startBounds) return actualMs >= startBounds[0];
    if (endBounds) return actualMs <= endBounds[1];
    return true;
  }

  const single = Array.isArray(filterValue) ? filterValue[0] : filterValue;
  const bounds = getUtcDayBounds(single);
  if (!bounds) return true;
  const [dayStart, dayEnd] = bounds;

  switch (operator) {
    case "eq":
      return actualMs >= dayStart && actualMs <= dayEnd;
    case "ne":
      return actualMs < dayStart || actualMs > dayEnd;
    case "lt":
      return actualMs < dayStart;
    case "lte":
      return actualMs <= dayEnd;
    case "gt":
      return actualMs > dayEnd;
    case "gte":
      return actualMs >= dayStart;
    default:
      return true;
  }
}

function matchesNumericFilter(
  cellValue: unknown,
  operator: FilterOperator,
  filterValue: string | string[],
): boolean {
  const actual = toNumeric(cellValue);
  if (actual === null) return false;

  if (operator === "isBetween") {
    const [rawMin, rawMax] = Array.isArray(filterValue)
      ? filterValue
      : [filterValue, ""];
    const min = toNumeric(rawMin);
    const max = toNumeric(rawMax);
    if (min !== null && max !== null) return actual >= min && actual <= max;
    if (min !== null) return actual >= min;
    if (max !== null) return actual <= max;
    return true;
  }

  const target = toNumeric(
    Array.isArray(filterValue) ? filterValue[0] : filterValue,
  );
  if (target === null) return true;

  switch (operator) {
    case "eq":
      return actual === target;
    case "ne":
      return actual !== target;
    case "lt":
      return actual < target;
    case "lte":
      return actual <= target;
    case "gt":
      return actual > target;
    case "gte":
      return actual >= target;
    default:
      return true;
  }
}

function matchesTextOrSelectFilter(
  cellValue: unknown,
  operator: FilterOperator,
  filterValue: string | string[],
): boolean {
  const actualValues = Array.isArray(cellValue)
    ? cellValue.map((v) => String(v).toLowerCase())
    : cellValue == null
      ? []
      : [String(cellValue).toLowerCase()];

  if (operator === "inArray" || operator === "notInArray") {
    const targets = (Array.isArray(filterValue) ? filterValue : [filterValue])
      .map((v) => v.trim().toLowerCase())
      .filter(Boolean);
    if (targets.length === 0) return true;
    const hasMatch = actualValues.some((val) => targets.includes(val));
    return operator === "notInArray" ? !hasMatch : hasMatch;
  }

  const target = (
    Array.isArray(filterValue) ? (filterValue[0] ?? "") : filterValue
  ).toLowerCase();
  const actual = actualValues.join(" ");

  switch (operator) {
    case "iLike":
      return actual.includes(target);
    case "notILike":
      return !actual.includes(target);
    case "eq":
      return actualValues.some((val) => val === target);
    case "ne":
      return actualValues.every((val) => val !== target);
    default:
      return true;
  }
}

export const dataTableFilterFn: FilterFn<TableFeatures, RowData> = (
  row,
  columnId,
  filterValue,
) => {
  if (!filterValue || typeof filterValue !== "object") return true;
  return matchesColumnFilter(
    row.getValue(columnId),
    filterValue as ColumnFilterItem,
  );
};

function matchesGlobalFilter<
  TFeatures extends TableFeatures,
  TData extends RowData,
>(row: Row<TFeatures, TData>, globalFilter: unknown): boolean {
  if (typeof globalFilter !== "string" || globalFilter.trim() === "") {
    return true;
  }
  const needle = globalFilter.trim().toLowerCase();
  for (const cell of row.getAllCells()) {
    const col = cell.column as { getCanGlobalFilter?: () => boolean };
    if (col.getCanGlobalFilter && !col.getCanGlobalFilter()) continue;
    const val = cell.getValue();
    if (val == null) continue;
    if (String(val).toLowerCase().includes(needle)) return true;
  }
  return false;
}

function filterRows<TFeatures extends TableFeatures, TData extends RowData>(
  rows: Row<TFeatures, TData>[],
  filters: ColumnFilterItem[],
  joinOperator: JoinOperator,
  globalFilter: unknown,
  excludeColumnId?: string,
): Row<TFeatures, TData>[] {
  const active = getActiveFilters(filters).filter(
    (f) => !excludeColumnId || f.id !== excludeColumnId,
  );
  const hasGlobal =
    typeof globalFilter === "string" && globalFilter.trim() !== "";

  if (active.length === 0 && !hasGlobal) return rows;

  return rows.filter((row) => {
    if (hasGlobal && !matchesGlobalFilter(row, globalFilter)) {
      return false;
    }
    if (active.length === 0) return true;

    if (joinOperator === "or") {
      return active.some((filter) =>
        matchesColumnFilter(row.getValue(filter.id), filter),
      );
    }

    return active.every((filter) =>
      matchesColumnFilter(row.getValue(filter.id), filter),
    );
  });
}

function toRowModel<TFeatures extends TableFeatures, TData extends RowData>(
  rows: Row<TFeatures, TData>[],
): RowModel<TFeatures, TData> {
  const rowsById: Record<string, Row<TFeatures, TData>> = {};
  for (const row of rows) {
    rowsById[row.id] = row;
  }
  return { rows, flatRows: rows, rowsById };
}

export function createDataTableFilteredRowModel<
  TFeatures extends TableFeatures,
  TData extends RowData = RowData,
>(): (table: Table<TFeatures, TData>) => () => RowModel<TFeatures, TData> {
  return (table) => () => {
    const coreModel = table.getCoreRowModel();
    const state = table.store.state as {
      columnFilters?: import("@tanstack/react-table").ColumnFilter[];
      joinOperator?: JoinOperator;
      globalFilter?: unknown;
    };
    const filters = asFilterItems(state.columnFilters ?? []);
    const joinOperator = state.joinOperator ?? "and";
    const globalFilter = state.globalFilter;

    return toRowModel(
      filterRows(coreModel.rows, filters, joinOperator, globalFilter),
    );
  };
}

export function createDataTableFacetedRowModel<
  TFeatures extends TableFeatures,
  TData extends RowData = RowData,
>(): (
  table: Table<TFeatures, TData>,
  columnId: string,
) => () => RowModel<TFeatures, TData> {
  return (table, columnId) => () => {
    const coreModel = table.getCoreRowModel();
    const state = table.store.state as {
      columnFilters?: import("@tanstack/react-table").ColumnFilter[];
      joinOperator?: JoinOperator;
      globalFilter?: unknown;
    };
    const filters = asFilterItems(state.columnFilters ?? []);
    const joinOperator = state.joinOperator ?? "and";
    const globalFilter = state.globalFilter;

    return toRowModel(
      filterRows(coreModel.rows, filters, joinOperator, globalFilter, columnId),
    );
  };
}
