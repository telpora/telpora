import type { ColumnDef, RowData } from "@tanstack/react-table";
import type { DataTableFeatures } from "./features";
import type {
  ColumnSortItem,
  FilterVariant,
  JoinOperator,
  ServerColumnMeta,
} from "./types";
import { DEFAULT_PAGE_SIZE, DEFAULT_PAGE_SIZE_OPTIONS } from "./utils";

export interface DataTableColumnConfig {
  filter?: FilterVariant | false;
  sortable?: boolean;
}

export interface DataTableConfigInput {
  columns?: Record<string, DataTableColumnConfig>;
  defaultPageSize?: number;
  pageSizeOptions?: readonly number[];
  defaultSorting?: ColumnSortItem[];
  defaultJoinOperator?: JoinOperator;
  enableGlobalFilter?: boolean;
  paramPrefix?: string | null;
}

export interface DataTableConfig {
  readonly __isDataTableConfig: true;
  columns: Record<string, DataTableColumnConfig>;
  filterVariants: Record<string, FilterVariant>;
  sortableIds: string[];
  defaultPageSize: number;
  pageSizeOptions: readonly number[];
  defaultSorting: ColumnSortItem[];
  defaultJoinOperator: JoinOperator;
  enableGlobalFilter: boolean;
  paramPrefix: string | null;
  urlKeys: Record<string, string>;
}

export function getIsDataTableConfig(
  value: unknown,
): value is DataTableConfig {
  return (
    typeof value === "object" &&
    value !== null &&
    "__isDataTableConfig" in value &&
    (value as DataTableConfig).__isDataTableConfig === true
  );
}

export function createDataTableConfig(
  input: DataTableConfigInput = {},
): DataTableConfig {
  const columns = input.columns ?? {};
  const filterVariants: Record<string, FilterVariant> = {};
  const sortableIds: string[] = [];

  for (const [id, col] of Object.entries(columns)) {
    if (col.filter) {
      filterVariants[id] = col.filter;
    }
    if (col.sortable !== false) {
      sortableIds.push(id);
    }
  }

  const prefix = input.paramPrefix ? `${input.paramPrefix}_` : "";
  const urlKeys: Record<string, string> = {
    page: `${prefix}page`,
    perPage: `${prefix}perPage`,
    sort: `${prefix}sort`,
    joinOperator: `${prefix}joinOperator`,
    search: `${prefix}search`,
    preset: `${prefix}preset`,
  };

  for (const id of Object.keys(filterVariants)) {
    urlKeys[id] = `${prefix}${id}`;
  }

  return {
    __isDataTableConfig: true,
    columns,
    filterVariants,
    sortableIds,
    defaultPageSize: input.defaultPageSize ?? DEFAULT_PAGE_SIZE,
    pageSizeOptions: input.pageSizeOptions ?? DEFAULT_PAGE_SIZE_OPTIONS,
    defaultSorting: input.defaultSorting ?? [],
    defaultJoinOperator: input.defaultJoinOperator ?? "and",
    enableGlobalFilter: input.enableGlobalFilter ?? true,
    paramPrefix: input.paramPrefix ?? null,
    urlKeys,
  };
}

export function createDataTableConfigFromColumns<TData extends RowData>(
  columns: readonly ColumnDef<DataTableFeatures, TData>[],
  overrides: DataTableConfigInput = {},
): DataTableConfig {
  const colMap: Record<string, DataTableColumnConfig> = {
    ...(overrides.columns ?? {}),
  };

  for (const col of columns) {
    const id = getColumnDefId(col);
    if (!id) continue;
    if (colMap[id]) continue;

    const variant = col.meta?.variant;
    const filterable = col.enableColumnFilter !== false && Boolean(variant);
    const sortable = col.enableSorting !== false;

    colMap[id] = {
      filter: filterable && variant ? variant : false,
      sortable,
    };
  }

  return createDataTableConfig({
    ...overrides,
    columns: colMap,
  });
}

export function applyColumnConfig<TData extends RowData>(
  column: ColumnDef<DataTableFeatures, TData>,
  columnConfigs: Record<string, DataTableColumnConfig>,
): ColumnDef<DataTableFeatures, TData> {
  const id = getColumnDefId(column);
  if (!id || !Object.prototype.hasOwnProperty.call(columnConfigs, id)) return column;

  const cfg = columnConfigs[id];
  if (!cfg) return column;

  return {
    ...column,
    enableSorting:
      column.enableSorting !== undefined ? column.enableSorting : cfg.sortable,
    enableColumnFilter:
      column.enableColumnFilter !== undefined
        ? column.enableColumnFilter
        : Boolean(cfg.filter),
    meta: {
      ...column.meta,
      variant: column.meta?.variant ?? (cfg.filter || undefined),
    },
  };
}

export function mergeServerColumnsMeta<TData extends RowData>(
  columns: readonly ColumnDef<DataTableFeatures, TData>[],
  serverColumns: Record<string, ServerColumnMeta>,
): ColumnDef<DataTableFeatures, TData>[] {
  return columns.map((col) => {
    const id = getColumnDefId(col);
    if (!id) return col;
    const serverMeta = serverColumns[id];
    if (!serverMeta) return col;

    const mergedOptions =
      col.meta?.options ??
      serverMeta.options?.map((opt) => ({
        label: opt.label,
        value: opt.value,
        count: opt.count,
      }));

    return {
      ...col,
      id,
      enableSorting:
        col.enableSorting !== undefined
          ? col.enableSorting
          : serverMeta.sortable,
      enableColumnFilter:
        col.enableColumnFilter !== undefined
          ? col.enableColumnFilter
          : serverMeta.filterable,
      enableGlobalFilter:
        col.enableGlobalFilter !== undefined
          ? col.enableGlobalFilter
          : serverMeta.searchable,
      meta: {
        ...col.meta,
        label: col.meta?.label ?? serverMeta.label,
        variant: col.meta?.variant ?? serverMeta.variant ?? undefined,
        placeholder:
          col.meta?.placeholder ?? serverMeta.placeholder ?? undefined,
        quickFilter: col.meta?.quickFilter ?? serverMeta.quickFilter,
        operators: col.meta?.operators ?? serverMeta.operators,
        options: mergedOptions,
        range: col.meta?.range ?? serverMeta.range ?? undefined,
        unit: col.meta?.unit ?? serverMeta.unit ?? undefined,
      },
    };
  });
}

export function getColumnDefId<TData extends RowData>(
  column: ColumnDef<DataTableFeatures, TData>,
): string | undefined {
  if (column.id) return column.id;
  if ("accessorKey" in column && typeof column.accessorKey === "string") {
    return column.accessorKey;
  }
  return undefined;
}
