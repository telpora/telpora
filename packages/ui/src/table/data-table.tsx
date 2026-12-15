import * as React from "react";
import {
  type ColumnDef,
  type PaginationState,
  type RowData,
  type RowSelectionState,
  type SortingState,
  columnFilteringFeature,
  createFilteredRowModel,
  createPaginatedRowModel,
  createSortedRowModel,
  filterFns,
  flexRender,
  rowPaginationFeature,
  rowSelectionFeature,
  rowSortingFeature,
  sortFns,
  tableFeatures,
  useTable,
} from "@tanstack/react-table";
import {
  ArrowDownIcon,
  ArrowUpIcon,
  ArrowsDownUpIcon,
  CaretLeftIcon,
  CaretRightIcon,
  MagnifyingGlassIcon,
  XIcon,
} from "@phosphor-icons/react";
import { Button } from "../primitives/button";
import { Checkbox } from "../primitives/checkbox";
import { Input } from "../primitives/input";
import { Skeleton } from "../primitives/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../primitives/table";
import { cn } from "../lib/cn";

export const dataTableFeatures = tableFeatures({
  columnFilteringFeature,
  rowSortingFeature,
  rowPaginationFeature,
  rowSelectionFeature,
  filteredRowModel: createFilteredRowModel(),
  sortedRowModel: createSortedRowModel(),
  paginatedRowModel: createPaginatedRowModel(),
  filterFns,
  sortFns,
});

export type DataTableFeatures = typeof dataTableFeatures;
export type DataTableColumn<TData extends RowData, TValue = unknown> = ColumnDef<
  DataTableFeatures,
  TData,
  TValue
>;

export interface DataTableProps<TData extends RowData> {
  data: TData[];
  columns: DataTableColumn<TData, any>[];
  loading?: boolean;
  skeletonRows?: number;
  searchable?: boolean;
  searchPlaceholder?: string;
  searchValue?: string;
  onSearchChange?: (value: string) => void;
  selectable?: boolean;
  getRowId?: (row: TData, index: number) => string;
  bulkActions?: (selectedRows: TData[], clearSelection: () => void) => React.ReactNode;
  toolbar?: React.ReactNode;
  emptyState?: React.ReactNode;
  pageSize?: number;
  pageIndex?: number;
  pageCount?: number;
  manualPagination?: boolean;
  onPageChange?: (pageIndex: number) => void;
  onRowClick?: (row: TData) => void;
  className?: string;
}

export function DataTable<TData extends RowData>({
  data,
  columns,
  loading = false,
  skeletonRows = 5,
  searchable = false,
  searchPlaceholder = "Search...",
  searchValue,
  onSearchChange,
  selectable = false,
  getRowId,
  bulkActions,
  toolbar,
  emptyState,
  pageSize = 20,
  pageIndex,
  pageCount,
  manualPagination = false,
  onPageChange,
  onRowClick,
  className,
}: DataTableProps<TData>) {
  const [sorting, setSorting] = React.useState<SortingState>([]);
  const [internalSearch, setInternalSearch] = React.useState("");
  const [rowSelection, setRowSelection] = React.useState<RowSelectionState>({});
  const [pagination, setPagination] = React.useState<PaginationState>({
    pageIndex: pageIndex ?? 0,
    pageSize,
  });

  React.useEffect(() => {
    if (pageIndex !== undefined) {
      setPagination((prev) => ({ ...prev, pageIndex }));
    }
  }, [pageIndex]);

  const activeSearch = searchValue ?? internalSearch;

  const filteredData = React.useMemo(() => {
    if (!searchable || onSearchChange || !activeSearch.trim()) return data;
    const needle = activeSearch.trim().toLowerCase();
    return data.filter((row) =>
      JSON.stringify(row).toLowerCase().includes(needle),
    );
  }, [data, searchable, onSearchChange, activeSearch]);

  const resolvedColumns = React.useMemo<DataTableColumn<TData, any>[]>(() => {
    if (!selectable) return columns;
    const selectCol: DataTableColumn<TData, unknown> = {
      id: "_select",
      enableSorting: false,
      header: ({ table }) => (
        <Checkbox
          aria-label="Select all rows"
          checked={table.getIsAllPageRowsSelected()}
          onCheckedChange={(checked) => table.toggleAllPageRowsSelected(Boolean(checked))}
        />
      ),
      cell: ({ row }) => (
        <div onClick={(e) => e.stopPropagation()}>
          <Checkbox
            aria-label="Select row"
            checked={row.getIsSelected()}
            onCheckedChange={(checked) => row.toggleSelected(Boolean(checked))}
          />
        </div>
      ),
    };
    return [selectCol, ...columns];
  }, [columns, selectable]);

  const table = useTable<DataTableFeatures, TData>(
    {
      features: dataTableFeatures,
      data: filteredData,
      columns: resolvedColumns,
      getRowId,
      manualPagination,
      pageCount,
      state: {
        sorting,
        pagination,
        rowSelection,
      },
      onSortingChange: setSorting,
      onRowSelectionChange: setRowSelection,
      onPaginationChange: (updater) => {
        const next =
          typeof updater === "function" ? updater(pagination) : updater;
        setPagination(next);
        onPageChange?.(next.pageIndex);
      },
    },
    (state) => state,
  );

  const selectedRows = selectable
    ? table.getSelectedRowModel().rows.map((r) => r.original)
    : [];

  const rows = table.getRowModel().rows;
  const totalPages = Math.max(1, table.getPageCount());
  const currentPage = table.state.pagination.pageIndex + 1;
  const isEmpty = !loading && rows.length === 0;

  return (
    <div className={cn("flex flex-col gap-3", className)}>
      {searchable || toolbar || (selectedRows.length > 0 && bulkActions) ? (
        <div className="flex flex-wrap items-center justify-between gap-2.5">
          <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2.5">
            {searchable ? (
              <div className="relative w-full max-w-xs">
                <MagnifyingGlassIcon
                  size={15}
                  className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-text-hint"
                />
                <Input
                  variant="filled"
                  value={activeSearch}
                  onChange={(e) => {
                    const next = e.target.value;
                    if (onSearchChange) onSearchChange(next);
                    else setInternalSearch(next);
                  }}
                  placeholder={searchPlaceholder}
                  className="h-9 bg-card pr-8 pl-9 text-xs"
                />
                {activeSearch ? (
                  <button
                    type="button"
                    aria-label="Clear search"
                    onClick={() => {
                      if (onSearchChange) onSearchChange("");
                      else setInternalSearch("");
                    }}
                    className="absolute top-1/2 right-2.5 -translate-y-1/2 rounded-md p-0.5 text-text-hint hover:bg-surface-hover hover:text-foreground"
                  >
                    <XIcon size={13} />
                  </button>
                ) : null}
              </div>
            ) : null}
            {selectedRows.length > 0 && bulkActions ? (
              <div className="flex items-center gap-2 rounded-full bg-secondary px-3 py-1 text-xs font-medium">
                <span>{selectedRows.length} selected</span>
                {bulkActions(selectedRows, () => setRowSelection({}))}
              </div>
            ) : null}
          </div>
          {toolbar ? <div className="flex items-center gap-2">{toolbar}</div> : null}
        </div>
      ) : null}

      {isEmpty ? (
        emptyState ? (
          <div>{emptyState}</div>
        ) : (
          <div className="flex flex-col items-center justify-center rounded-2xl bg-card px-6 py-12 text-center text-xs text-muted-foreground">
            No results found.
          </div>
        )
      ) : (
        <div className="overflow-hidden rounded-2xl bg-card">
          <Table>
            <TableHeader>
              {table.getHeaderGroups().map((headerGroup) => (
                <TableRow key={headerGroup.id}>
                  {headerGroup.headers.map((header) => {
                    const canSort = header.column.getCanSort();
                    const sorted = header.column.getIsSorted();
                    return (
                      <TableHead key={header.id}>
                        {header.isPlaceholder ? null : canSort ? (
                          <button
                            type="button"
                            onClick={header.column.getToggleSortingHandler()}
                            className="inline-flex items-center gap-1.5 font-medium hover:text-foreground"
                          >
                            {flexRender(
                              header.column.columnDef.header,
                              header.getContext(),
                            )}
                            {sorted === "asc" ? (
                              <ArrowUpIcon size={13} />
                            ) : sorted === "desc" ? (
                              <ArrowDownIcon size={13} />
                            ) : (
                              <ArrowsDownUpIcon size={13} className="opacity-45" />
                            )}
                          </button>
                        ) : (
                          flexRender(
                            header.column.columnDef.header,
                            header.getContext(),
                          )
                        )}
                      </TableHead>
                    );
                  })}
                </TableRow>
              ))}
            </TableHeader>
            <TableBody>
              {loading
                ? Array.from({ length: skeletonRows }).map((_, idx) => (
                    <TableRow key={`skeleton-${idx}`}>
                      {resolvedColumns.map((__, cIdx) => (
                        <TableCell key={`skeleton-${idx}-${cIdx}`}>
                          <Skeleton
                            className={cn(
                              "h-4 rounded-md",
                              cIdx === 0 ? "w-44" : cIdx === resolvedColumns.length - 1 ? "ml-auto w-16" : "w-24",
                            )}
                          />
                        </TableCell>
                      ))}
                    </TableRow>
                  ))
                : rows.map((row) => (
                    <TableRow
                      key={row.id}
                      data-state={row.getIsSelected() ? "selected" : undefined}
                      onClick={onRowClick ? () => onRowClick(row.original) : undefined}
                      className={cn(onRowClick && "cursor-pointer")}
                    >
                      {row.getAllCells().map((cell) => (
                        <TableCell key={cell.id}>
                          {flexRender(cell.column.columnDef.cell, cell.getContext())}
                        </TableCell>
                      ))}
                    </TableRow>
                  ))}
            </TableBody>
          </Table>
        </div>
      )}

      {totalPages > 1 ? (
        <div className="flex items-center justify-between px-1 text-xs text-muted-foreground">
          <span className="tabular-nums">
            Page {currentPage} of {totalPages}
          </span>
          <div className="flex items-center gap-1.5">
            <Button
              variant="secondary"
              size="sm"
              disabled={!table.getCanPreviousPage()}
              onClick={() => table.previousPage()}
            >
              <CaretLeftIcon size={13} />
              Previous
            </Button>
            <Button
              variant="secondary"
              size="sm"
              disabled={!table.getCanNextPage()}
              onClick={() => table.nextPage()}
            >
              Next
              <CaretRightIcon size={13} />
            </Button>
          </div>
        </div>
      ) : null}
    </div>
  );
}
