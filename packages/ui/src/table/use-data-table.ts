import {
  type ColumnDef,
  type ColumnFiltersState,
  functionalUpdate,
  type PaginationState,
  type RowData,
  type SortingState,
  type TableOptions,
  type TableState,
  type Updater,
  useTable,
} from "@tanstack/react-table";
import * as React from "react";
import { createMemoryAdapter, createUrlAdapter } from "./lib/adapters";
import {
  applyColumnConfig,
  createDataTableConfigFromColumns,
  type DataTableConfig,
  type DataTableConfigInput,
  getIsDataTableConfig,
} from "./lib/config";
import { type DataTableFeatures, dataTableFeatures } from "./lib/features";
import {
  getColumnFilters,
  getColumnFiltersKey,
  getIsSameSorting,
  parseColumnFilter,
  parseSorting,
  serializeColumnFilter,
  serializeSorting,
  sortColumnFiltersByIds,
} from "./lib/parsers";
import type {
  ColumnFilterItem,
  DataTableDensity,
  DataTableQueryAdapter,
  JoinOperator,
} from "./lib/types";
import { asFilterItems, getActiveFilters } from "./lib/utils";

const DEFAULT_DEBOUNCE_MS = 300;

interface FiltersDraft {
  filters: ColumnFiltersState;
  urlFiltersKey: string;
}

type InitialTableState = Partial<TableState<DataTableFeatures>>;

export type UseDataTableProps<TData extends RowData> = Omit<
  TableOptions<DataTableFeatures, TData>,
  | "state"
  | "onPaginationChange"
  | "onSortingChange"
  | "onColumnFiltersChange"
  | "onGlobalFilterChange"
  | "onJoinOperatorChange"
  | "pageCount"
  | "features"
  | "initialState"
  | "enableGlobalFilter"
  | "pageSizeOptions"
  | "manualFiltering"
  | "manualPagination"
  | "autoResetPageIndex"
  | "manualSorting"
> & {
  columns: ColumnDef<DataTableFeatures, TData>[];
  config?: DataTableConfig | DataTableConfigInput;
  adapter?: DataTableQueryAdapter;
  history?: "push" | "replace";
  scroll?: boolean;
  debounceMs?: number;
  persistKey?: string;
  initialDensity?: DataTableDensity;
  initialState?: Omit<
    InitialTableState,
    | "columnFilters"
    | "globalFilter"
    | "sorting"
    | "pagination"
    | "joinOperator"
  >;
} & (
    | {
        mode?: "server";
        pageCount: number;
      }
    | {
        mode: "client";
        pageCount?: never;
      }
  );

export function useDataTable<TData extends RowData>({
  config: configProp,
  columns,
  mode = "server",
  pageCount,
  adapter: adapterProp,
  initialState,
  history = "replace",
  scroll = false,
  debounceMs = DEFAULT_DEBOUNCE_MS,
  persistKey,
  initialDensity = "normal",
  ...props
}: UseDataTableProps<TData>) {
  const isServer = mode === "server";

  const defaultAdapterRef = React.useRef<DataTableQueryAdapter | null>(null);
  if (!adapterProp && !defaultAdapterRef.current) {
    defaultAdapterRef.current =
      typeof window !== "undefined" ? createUrlAdapter() : createMemoryAdapter();
  }
  const adapter = adapterProp ?? defaultAdapterRef.current!;

  const builtConfig = getIsDataTableConfig(configProp) ? configProp : undefined;
  const config = React.useMemo(
    () => builtConfig ?? createDataTableConfigFromColumns(columns, configProp),
    [builtConfig, columns, configProp],
  );

  const { enableGlobalFilter, pageSizeOptions, filterVariants, urlKeys } =
    config;

  const tableColumns = React.useMemo(
    () =>
      builtConfig
        ? columns.map((column) => applyColumnConfig(column, builtConfig.columns))
        : columns,
    [columns, builtConfig],
  );

  const filterableIds = React.useMemo(
    () => Object.keys(filterVariants),
    [filterVariants],
  );

  const allUrlKeys = React.useMemo(
    () => [
      urlKeys.page!,
      urlKeys.perPage!,
      urlKeys.sort!,
      urlKeys.joinOperator!,
      urlKeys.search!,
      ...filterableIds.map((id) => urlKeys[id] ?? id),
    ],
    [urlKeys, filterableIds],
  );

  const [adapterTick, setAdapterTick] = React.useState(0);
  React.useEffect(() => {
    return adapter.subscribe(() => setAdapterTick((t) => t + 1));
  }, [adapter]);

  const rawParams = React.useMemo(
    () => adapter.read(allUrlKeys),
    // adapterTick triggers re-read when adapter notifies subscribers
    [adapter, allUrlKeys, adapterTick],
  );

  const page = React.useMemo(() => {
    const raw = rawParams[urlKeys.page!]?.[0];
    const parsed = raw ? Number.parseInt(raw, 10) : 1;
    return Number.isFinite(parsed) && parsed >= 1 ? parsed : 1;
  }, [rawParams, urlKeys.page]);

  const perPage = React.useMemo(() => {
    const raw = rawParams[urlKeys.perPage!]?.[0];
    const parsed = raw ? Number.parseInt(raw, 10) : config.defaultPageSize;
    return Number.isFinite(parsed) && parsed >= 1
      ? parsed
      : config.defaultPageSize;
  }, [rawParams, urlKeys.perPage, config.defaultPageSize]);

  const sorting = React.useMemo<SortingState>(() => {
    const raw = rawParams[urlKeys.sort!]?.[0];
    if (!raw) return config.defaultSorting;
    return (
      parseSorting(raw, config.sortableIds.length > 0 ? config.sortableIds : null) ??
      config.defaultSorting
    );
  }, [rawParams, urlKeys.sort, config.defaultSorting, config.sortableIds]);

  const joinOperator = React.useMemo<JoinOperator>(() => {
    const raw = rawParams[urlKeys.joinOperator!]?.[0];
    return raw === "or" || raw === "and" ? raw : config.defaultJoinOperator;
  }, [rawParams, urlKeys.joinOperator, config.defaultJoinOperator]);

  const search = React.useMemo(
    () => rawParams[urlKeys.search!]?.[0] ?? "",
    [rawParams, urlKeys.search],
  );

  const filterKeyOrder = React.useMemo(() => {
    const filterUrlKeys = filterableIds.map((id) => urlKeys[id] ?? id);
    const idByUrlKey = new Map(
      filterableIds.map((id) => [urlKeys[id] ?? id, id]),
    );
    return adapter
      .readKeyOrder(filterUrlKeys)
      .flatMap((key) => idByUrlKey.get(key) ?? []);
  }, [adapter, filterableIds, urlKeys, adapterTick]);

  const urlFilters = React.useMemo(() => {
    const byId: Partial<Record<string, ColumnFilterItem[]>> = {};
    for (const id of filterableIds) {
      const variant = filterVariants[id];
      if (!variant) continue;
      const values = rawParams[urlKeys[id] ?? id] ?? [];
      const parsed = values
        .map((val) => parseColumnFilter(id, variant, val))
        .filter((item): item is ColumnFilterItem => item !== null);
      if (parsed.length > 0) byId[id] = parsed;
    }
    return sortColumnFiltersByIds(
      getColumnFilters(filterableIds, byId),
      filterKeyOrder,
    );
  }, [filterableIds, filterVariants, rawParams, urlKeys, filterKeyOrder]);

  const urlFiltersKey = getColumnFiltersKey(urlFilters);

  const [filtersDraft, setFiltersDraft] = React.useState<FiltersDraft | null>(
    null,
  );
  const columnFilters =
    filtersDraft?.urlFiltersKey === urlFiltersKey
      ? filtersDraft.filters
      : (urlFilters as unknown as ColumnFiltersState);

  const lastPage =
    isServer && pageCount !== undefined && pageCount >= 0
      ? Math.max(pageCount, 1)
      : Number.POSITIVE_INFINITY;
  const shownPage = Math.min(page, lastPage);

  const pagination = React.useMemo<PaginationState>(
    () => ({ pageIndex: shownPage - 1, pageSize: perPage }),
    [shownPage, perPage],
  );

  React.useEffect(() => {
    if (page === shownPage) return;
    adapter.write(
      { [urlKeys.page!]: shownPage > 1 ? String(shownPage) : null },
      { history: "replace", scroll, immediate: true },
    );
  }, [page, shownPage, adapter, urlKeys.page, scroll]);

  const debounceTimerRef = React.useRef<ReturnType<typeof setTimeout> | null>(
    null,
  );
  const pendingPatchRef = React.useRef<Record<string, string | string[] | null>>(
    {},
  );

  React.useEffect(() => {
    return () => {
      if (debounceTimerRef.current) clearTimeout(debounceTimerRef.current);
    };
  }, []);

  const writeQuery = React.useCallback(
    (
      patch: Record<string, string | string[] | null>,
      immediate = false,
    ) => {
      if (immediate || !isServer || debounceMs <= 0) {
        if (debounceTimerRef.current) {
          clearTimeout(debounceTimerRef.current);
          debounceTimerRef.current = null;
        }
        const merged = { ...pendingPatchRef.current, ...patch };
        pendingPatchRef.current = {};
        adapter.write(merged, { history, scroll, immediate: true });
        return;
      }

      Object.assign(pendingPatchRef.current, patch);
      if (debounceTimerRef.current) clearTimeout(debounceTimerRef.current);
      debounceTimerRef.current = setTimeout(() => {
        const merged = { ...pendingPatchRef.current };
        pendingPatchRef.current = {};
        debounceTimerRef.current = null;
        adapter.write(merged, { history, scroll, debounceMs });
      }, debounceMs);
    },
    [adapter, debounceMs, history, isServer, scroll],
  );

  const getNextPagination = useChainedUpdate(pagination);
  const onPaginationChange = (updater: Updater<PaginationState>) => {
    const next = getNextPagination(updater);
    const patch: Record<string, string | null> = {};
    if (next.pageIndex !== pagination.pageIndex) {
      patch[urlKeys.page!] = next.pageIndex > 0 ? String(next.pageIndex + 1) : null;
    }
    if (next.pageSize !== pagination.pageSize) {
      patch[urlKeys.perPage!] =
        next.pageSize !== config.defaultPageSize ? String(next.pageSize) : null;
      patch[urlKeys.page!] = null;
    }
    if (Object.keys(patch).length > 0) writeQuery(patch, true);
  };

  const getNextSorting = useChainedUpdate(sorting);
  const onSortingChange = (updater: Updater<SortingState>) => {
    const next = getNextSorting(updater);
    if (getIsSameSorting(next, sorting)) return;
    const isDefault = getIsSameSorting(next, config.defaultSorting);
    writeQuery(
      {
        [urlKeys.sort!]:
          next.length === 0 || isDefault ? null : serializeSorting(next),
        [urlKeys.page!]: null,
      },
      true,
    );
  };

  const getNextJoinOperator = useChainedUpdate(joinOperator);
  const onJoinOperatorChange = (updater: Updater<JoinOperator>) => {
    const next = getNextJoinOperator(updater);
    if (next === joinOperator) return;
    writeQuery(
      {
        [urlKeys.joinOperator!]:
          next === config.defaultJoinOperator ? null : next,
        [urlKeys.page!]: null,
      },
      true,
    );
  };

  const globalFilter = enableGlobalFilter ? search : "";
  const getNextGlobalFilter = useChainedUpdate<unknown>(globalFilter);
  const onGlobalFilterChange = (updater: Updater<unknown>) => {
    if (!enableGlobalFilter) return;
    const raw = getNextGlobalFilter(updater);
    const value =
      typeof raw === "string"
        ? raw
        : typeof raw === "number"
          ? String(raw)
          : "";
    if (value === search) return;
    writeQuery(
      {
        [urlKeys.search!]: value || null,
        [urlKeys.page!]: null,
      },
      value === "",
    );
  };

  const getNextColumnFilters = useChainedUpdate(columnFilters);
  const onColumnFiltersChange = (updater: Updater<ColumnFiltersState>) => {
    const filters = getNextColumnFilters(updater);
    const activeFilters = getActiveFilters(asFilterItems(filters)).filter(
      (filter) => Object.prototype.hasOwnProperty.call(filterVariants, filter.id),
    );
    const nextUrlFiltersKey = getColumnFiltersKey(activeFilters);

    setFiltersDraft({ filters, urlFiltersKey: nextUrlFiltersKey });

    if (
      nextUrlFiltersKey === urlFiltersKey &&
      getFilterColumnOrder(activeFilters) === getFilterColumnOrder(urlFilters)
    ) {
      return;
    }

    const patch: Record<string, string[] | null> = {};
    for (const id of filterableIds) {
      patch[urlKeys[id] ?? id] = null;
    }
    for (const filter of activeFilters) {
      const key = urlKeys[filter.id] ?? filter.id;
      const existing = patch[key] ?? [];
      existing.push(serializeColumnFilter(filter));
      patch[key] = existing;
    }
    patch[urlKeys.page!] = null;

    writeQuery(patch, activeFilters.length < urlFilters.length);
  };

  const [density, setDensityState] = React.useState<DataTableDensity>(() => {
    if (persistKey && typeof window !== "undefined") {
      try {
        const saved = window.localStorage.getItem(`table:${persistKey}:density`);
        if (
          saved === "compact" ||
          saved === "normal" ||
          saved === "comfortable"
        ) {
          return saved;
        }
      } catch {
        // ignore storage errors
      }
    }
    return initialDensity;
  });

  const setDensity = React.useCallback(
    (next: DataTableDensity) => {
      setDensityState(next);
      if (persistKey && typeof window !== "undefined") {
        try {
          window.localStorage.setItem(`table:${persistKey}:density`, next);
        } catch {
          // ignore storage errors
        }
      }
    },
    [persistKey],
  );

  const [initialTableState] = React.useState<InitialTableState>(() => {
    let persistedVisibility = initialState?.columnVisibility;
    if (persistKey && typeof window !== "undefined") {
      try {
        const raw = window.localStorage.getItem(
          `table:${persistKey}:visibility`,
        );
        if (raw) persistedVisibility = JSON.parse(raw) as Record<string, boolean>;
      } catch {
        // ignore storage errors
      }
    }
    return {
      ...initialState,
      ...(persistedVisibility !== undefined
        ? { columnVisibility: persistedVisibility }
        : {}),
      sorting: config.defaultSorting,
      pagination: { pageIndex: 0, pageSize: config.defaultPageSize },
      joinOperator: config.defaultJoinOperator,
    };
  });

  const table = useTable(
    {
      ...props,
      features: dataTableFeatures,
      columns: tableColumns,
      enableGlobalFilter,
      pageSizeOptions,
      initialState: initialTableState,
      pageCount: isServer ? pageCount : undefined,
      state: {
        pagination,
        sorting,
        columnFilters,
        joinOperator,
        globalFilter,
      },
      onPaginationChange,
      onSortingChange,
      onColumnFiltersChange,
      onJoinOperatorChange,
      onGlobalFilterChange,
      manualPagination: isServer,
      autoResetPageIndex: false,
      manualSorting: isServer,
      manualFiltering: isServer,
    },
    selectTableState,
  );

  React.useEffect(() => {
    if (!persistKey || typeof window === "undefined") return;
    const sub = table.atoms.columnVisibility.subscribe((visibility) => {
      try {
        window.localStorage.setItem(
          `table:${persistKey}:visibility`,
          JSON.stringify(visibility),
        );
      } catch {
        // ignore storage errors
      }
    });
    return () => sub.unsubscribe();
  }, [persistKey, table]);

  return { table, density, setDensity };
}

function getFilterColumnOrder(filters: ColumnFilterItem[]) {
  return JSON.stringify([...new Set(filters.map((filter) => filter.id))]);
}

function selectTableState(state: TableState<DataTableFeatures>) {
  return {
    columnFilters: state.columnFilters,
    globalFilter: state.globalFilter,
    joinOperator: state.joinOperator,
    pagination: state.pagination,
    sorting: state.sorting,
  };
}

function useChainedUpdate<TValue>(value: TValue) {
  const pendingRef = React.useRef<{ base: TValue; next: TValue } | null>(null);

  return (updater: Updater<TValue>) => {
    const pending = pendingRef.current;
    const next = functionalUpdate(
      updater,
      pending?.base === value ? pending.next : value,
    );
    pendingRef.current = { base: value, next };
    return next;
  };
}
