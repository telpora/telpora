import type { ColumnSort, Row, RowData } from "@tanstack/react-table";
import type * as React from "react";
import type { DataTableFeatures } from "./features";

export type FilterVariant =
  | "text"
  | "number"
  | "range"
  | "date"
  | "dateRange"
  | "boolean"
  | "select"
  | "multiSelect";

export type FilterOperator =
  | "iLike"
  | "notILike"
  | "eq"
  | "ne"
  | "inArray"
  | "notInArray"
  | "isEmpty"
  | "isNotEmpty"
  | "lt"
  | "lte"
  | "gt"
  | "gte"
  | "isBetween";

export type JoinOperator = "and" | "or";

export interface Option {
  label: string;
  value: string;
  count?: number;
  icon?: React.ComponentType<React.ComponentProps<"svg">>;
}

export interface ColumnFilterItem<TColumnId extends string = string> {
  id: TColumnId;
  value: string | string[];
  variant: FilterVariant;
  operator: FilterOperator;
  filterId: string;
}

export interface ColumnSortItem<
  TColumnId extends string = string,
> extends ColumnSort {
  id: TColumnId;
}

export type ColumnAggregation<TData extends RowData = RowData> =
  | "sum"
  | "avg"
  | "count"
  | "min"
  | "max"
  | ((rows: Row<DataTableFeatures, TData>[]) => React.ReactNode);

export type CellTooltipFn<TRow = unknown> = (
  row: TRow,
  value: unknown,
) => React.ReactNode | null | undefined;

export interface DataTableColumnMeta {
  label?: string;
  placeholder?: string;
  variant?: FilterVariant;
  options?: Option[];
  range?: [number, number];
  unit?: string;
  icon?: React.ComponentType<React.ComponentProps<"svg">>;
  /** Render inline quick-filter control in toolbar (defaults to true when filterable). */
  quickFilter?: boolean;
  /** Opt-in to client-side facet counts (OFF by default everywhere). */
  showCounts?: boolean;
  /** Optional narrowed operator allowlist for this column. */
  operators?: FilterOperator[];
  /** Fixed bottom cell tooltip. `true` shows only when text is truncated. */
  cellTooltip?: boolean | CellTooltipFn<unknown>;
  align?: "left" | "center" | "right";
  format?:
    | "money"
    | "bytes"
    | "percent"
    | "number"
    | "compact"
    | "duration"
    | "date"
    | "datetime";
  aggregation?: ColumnAggregation;
}

export interface ServerColumnMeta {
  id: string;
  label: string;
  variant: FilterVariant | null;
  placeholder: string | null;
  sortable: boolean;
  searchable: boolean;
  filterable: boolean;
  quickFilter: boolean;
  hidden: boolean;
  operators?: FilterOperator[];
  options?: Array<{
    label: string;
    value: string;
    count?: number;
  }>;
  range?: [number, number] | null;
  unit?: string | null;
}

export interface ServerPresetMeta {
  id: string;
  label: string;
  count?: number;
  filters: ColumnFilterItem[];
}

export interface DataTablePayload<
  TRow extends RowData = Record<string, unknown>,
> {
  name: string | null;
  data: TRow[];
  meta: {
    page: number;
    perPage: number;
    pageCount: number;
    total: number;
    perPageOptions: number[];
    paramPrefix: string | null;
  };
  state: {
    sorting: ColumnSortItem[];
    filters: ColumnFilterItem[];
    joinOperator: JoinOperator;
    search: string;
    preset: string | null;
  };
  columns: Record<string, ServerColumnMeta>;
  defaultSorting: ColumnSortItem[];
  presets?: ServerPresetMeta[];
  aggregates?: Record<string, Record<string, number | string | null>>;
}

export interface DataTableQueryWriteOptions {
  history?: "push" | "replace";
  scroll?: boolean;
  debounceMs?: number;
  immediate?: boolean;
}

export interface DataTableQueryAdapter {
  read: (keys: readonly string[]) => Record<string, string[]>;
  readKeyOrder: (keys: readonly string[]) => string[];
  write: (
    patch: Record<string, string | string[] | null>,
    options?: DataTableQueryWriteOptions,
  ) => void;
  subscribe: (onChange: () => void) => () => void;
}

export type DataTableDensity = "compact" | "normal" | "comfortable";

export interface ConfirmationConfig {
  title: string;
  description?: string;
  confirmText?: string;
  cancelText?: string;
  variant?: "default" | "destructive";
}

export interface DataTableActionDescriptor {
  method?: "get" | "post" | "put" | "patch" | "delete";
  url: string;
  data?: Record<string, unknown>;
  preserveScroll?: boolean;
  preserveState?: boolean;
  successMessage?: string;
  errorMessage?: string;
  onSuccess?: () => void;
  onError?: (errors: unknown) => void;
}

export type DataTableActionResult =
  | void
  | Promise<unknown>
  | DataTableActionDescriptor;

export interface RowActionOption {
  label: string;
  value: string | number;
  icon?: React.ComponentType<React.ComponentProps<"svg">>;
}

export interface SeparatorRowItem {
  separator: true;
  groupLabel?: never;
  label?: never;
}

export interface GroupRowItem {
  groupLabel: string;
  separator?: never;
  label?: never;
}

export interface ActionRowItem<TRow extends RowData = RowData> {
  separator?: false;
  groupLabel?: never;
  label: string;
  icon?: React.ComponentType<React.ComponentProps<"svg">>;
  shortcut?: string;
  variant?: "default" | "destructive";
  disabled?: boolean;
  hidden?: boolean;
  href?: string;
  confirm?: ConfirmationConfig | ((row: TRow) => ConfirmationConfig);
  onSelect?: (row: TRow) => DataTableActionResult;
  value?: string | number;
  options?: RowActionOption[];
  onValueChange?: (
    value: string | number,
    row: TRow,
  ) => DataTableActionResult;
  children?: RowActionItem<TRow>[];
}

export type RowActionItem<TRow extends RowData = RowData> =
  | SeparatorRowItem
  | GroupRowItem
  | ActionRowItem<TRow>;

export interface BulkActionContext<TRow extends RowData = RowData> {
  rows: TRow[];
  ids: (string | number)[];
  count: number;
  clearSelection: () => void;
  exportSelectedCSV: (opts?: { filename?: string }) => void;
}

export type BulkActionItem<TRow extends RowData = RowData> =
  | {
      preset: "export-csv";
      filename?: string;
      label?: string;
      icon?: React.ComponentType<React.ComponentProps<"svg">>;
      tooltip?: string;
    }
  | {
      preset?: never;
      label?: string;
      icon?: React.ComponentType<React.ComponentProps<"svg">>;
      tooltip?: string;
      shortcut?: string;
      variant?: "default" | "destructive" | "secondary" | "outline";
      disabled?: boolean;
      confirm?:
        | ConfirmationConfig
        | ((ctx: BulkActionContext<TRow>) => ConfirmationConfig);
      onSelect?: (ctx: BulkActionContext<TRow>) => DataTableActionResult;
      options?: Array<{
        label: string;
        value: string | number;
        icon?: React.ComponentType<React.ComponentProps<"svg">>;
      }>;
      onSelectOption?: (
        value: string | number,
        ctx: BulkActionContext<TRow>,
      ) => DataTableActionResult;
    };

export interface ToolbarAction {
  label: string;
  icon?: React.ComponentType<React.ComponentProps<"svg">>;
  href?: string;
  onClick?: () => void;
  variant?: "default" | "outline" | "secondary";
}

export interface EmptyStateConfig {
  icon?: React.ComponentType<React.ComponentProps<"svg">>;
  title?: string;
  description?: string;
  action?: {
    label: string;
    onClick: () => void;
  };
}

export interface DataTablePreset {
  id: string;
  label: string;
  icon?: React.ComponentType<React.ComponentProps<"svg">>;
  count?: number;
  filters: ColumnFilterItem[];
}
