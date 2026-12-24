import {
  FlexRender,
  type ReactTable,
  type Row,
  type RowData,
  Subscribe,
} from "@tanstack/react-table";
import * as React from "react";
import { cn } from "../lib/cn";
import { useDirection } from "../primitives/direction";
import {
  Table,
  TableBody,
  TableCell,
  TableFooter,
  TableHead,
  TableHeader,
  TableRow,
} from "../primitives/table";
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "../primitives/tooltip";
import { DataTablePagination } from "./data-table-pagination";
import type { DataTableFeatures } from "./lib/features";
import { formatBytes, formatMoney, formatNumber } from "./lib/formatters";
import type { DataTableDensity } from "./lib/types";
import {
  getAriaSort,
  getColumnPinningStyle,
  getColumnSizingStyle,
  getVisibleSelectedRows,
} from "./lib/utils";

export interface DataTableProps<TData extends RowData> extends React.ComponentProps<"div"> {
  table: ReactTable<DataTableFeatures, TData, unknown>;
  actionBar?: React.ReactNode;
  stickyHeader?: boolean;
  withPagination?: boolean;
  density?: DataTableDensity;
  isLoading?: boolean;
  emptyState?: React.ReactNode;
  onRowClick?: (row: TData) => void;
  renderSubComponent?: (props: {
    row: Row<DataTableFeatures, TData>;
  }) => React.ReactNode;
  aggregates?: Record<string, Record<string, number | string | null>>;
  onEscapeKeyDown?: (event: KeyboardEvent) => void;
}

function getDensityCellClass(density: DataTableDensity = "normal", isHeader = false) {
  switch (density) {
    case "compact":
      return isHeader ? "h-8 px-2.5 py-1 text-xs" : "px-2.5 py-1.5 text-xs";
    case "comfortable":
      return isHeader ? "h-11 px-4 py-2.5 text-xs" : "px-4 py-3.5 text-sm";
    case "normal":
    default:
      return isHeader ? "h-10 px-3 py-2 text-xs" : "px-3 py-2.5 text-[13.5px]";
  }
}

export function DataTable<TData extends RowData>({
  table,
  actionBar,
  stickyHeader = false,
  withPagination = true,
  density = "normal",
  isLoading = false,
  emptyState,
  onRowClick,
  renderSubComponent,
  aggregates,
  onEscapeKeyDown,
  children,
  className,
  "aria-label": ariaLabel,
  "aria-labelledby": ariaLabelledBy,
  ...props
}: DataTableProps<TData>) {
  const dir = useDirection();

  function onTableKeyDown(event: React.KeyboardEvent<HTMLDivElement>) {
    const nativeEvent = event.nativeEvent;
    if (event.key !== "Escape" || nativeEvent.defaultPrevented) return;
    if (
      !(event.target instanceof Node) ||
      !event.currentTarget.contains(event.target)
    ) {
      return;
    }

    const selectedRows = getVisibleSelectedRows(table);
    if (selectedRows.length === 0) return;

    onEscapeKeyDown?.(nativeEvent);
    if (nativeEvent.defaultPrevented) return;

    event.preventDefault();
    table.resetRowSelection();
  }

  return (
    <div
      data-slot="data-table"
      dir={dir}
      className={cn("flex w-full flex-col gap-2.5 overflow-auto", className)}
      {...props}
    >
      {children}

      <TooltipProvider delay={400}>
        <div
          className={cn(
            "overflow-hidden rounded-xl border border-border bg-card transition-opacity",
            stickyHeader &&
              "min-h-0 scroll-pt-10 overflow-auto [&>[data-slot=table-container]]:overflow-visible",
            isLoading && "pointer-events-none opacity-70",
          )}
          onKeyDown={onTableKeyDown}
        >
        <table.Subscribe
          selector={(state) => ({
            sorting: state.sorting,
            columnPinning: state.columnPinning,
            columnSizing: state.columnSizing,
            columnVisibility: state.columnVisibility,
            expanded: state.expanded,
            pagination: state.pagination,
            columnFilters: state.columnFilters,
            globalFilter: state.globalFilter,
            joinOperator: state.joinOperator,
          })}
        >
          {({ sorting }) => {
            const rows = table.getRowModel().rows;
            const visibleColumns = table.getVisibleLeafColumns();
            const hasAggregates = Boolean(
              aggregates && Object.keys(aggregates).length > 0,
            );

            return (
              <Table
                style={getColumnSizingStyle(table)}
                aria-label={ariaLabel}
                aria-labelledby={ariaLabelledBy}
              >
                <TableHeader
                  className={cn(
                    stickyHeader && "sticky top-0 z-20 bg-card",
                  )}
                >
                  {table.getHeaderGroups().map((headerGroup) => (
                    <TableRow key={headerGroup.id}>
                      {headerGroup.headers.map((header) => (
                        <TableHead
                          key={header.id}
                          colSpan={header.colSpan}
                          aria-sort={getAriaSort(sorting, header.column.id)}
                          className={cn(
                            "bg-card",
                            getDensityCellClass(density, true),
                            header.column.columnDef.meta?.align === "right" &&
                              "text-right",
                            header.column.columnDef.meta?.align === "center" &&
                              "text-center",
                          )}
                          style={getColumnPinningStyle({
                            column: header.column,
                            withBorder: true,
                          })}
                        >
                          {header.isPlaceholder ? null : (
                            <FlexRender header={header} />
                          )}
                        </TableHead>
                      ))}
                    </TableRow>
                  ))}
                </TableHeader>
                <TableBody>
                  {rows.length > 0 ? (
                    rows.map((row) => (
                      <React.Fragment key={row.id}>
                        <DataTableRow
                          row={row}
                          density={density}
                          onRowClick={onRowClick}
                        />
                        {renderSubComponent && row.getIsExpanded() && (
                          <TableRow className="bg-surface-recessed/40 hover:bg-surface-recessed/40">
                            <TableCell
                              colSpan={visibleColumns.length || 1}
                              className="p-0"
                            >
                              {renderSubComponent({ row })}
                            </TableCell>
                          </TableRow>
                        )}
                      </React.Fragment>
                    ))
                  ) : (
                    <TableRow className="hover:bg-transparent">
                      <TableCell
                        colSpan={visibleColumns.length || 1}
                        className="h-24 text-center text-text-muted"
                      >
                        {emptyState ?? "No results."}
                      </TableCell>
                    </TableRow>
                  )}
                </TableBody>
                {hasAggregates && rows.length > 0 && (
                  <TableFooter>
                    <TableRow>
                      {visibleColumns.map((column) => {
                        const colAgg = aggregates?.[column.id];
                        const meta = column.columnDef.meta;
                        const firstEntry = colAgg
                          ? Object.entries(colAgg)[0]
                          : undefined;
                        let formatted: React.ReactNode = null;
                        if (firstEntry && firstEntry[1] != null) {
                          const raw = firstEntry[1];
                          if (meta?.format === "bytes") {
                            formatted = formatBytes(raw);
                          } else if (meta?.format === "money") {
                            formatted = formatMoney(raw, {
                              currency: meta.unit ?? "USD",
                            });
                          } else {
                            formatted = formatNumber(raw);
                          }
                        }

                        return (
                          <TableCell
                            key={column.id}
                            className={cn(
                              getDensityCellClass(density, false),
                              "font-mono text-xs font-medium tabular-nums",
                              meta?.align === "right" && "text-right",
                              meta?.align === "center" && "text-center",
                            )}
                            style={getColumnPinningStyle({
                              column,
                              withBorder: true,
                            })}
                          >
                            {formatted}
                          </TableCell>
                        );
                      })}
                    </TableRow>
                  </TableFooter>
                )}
              </Table>
            );
          }}
        </table.Subscribe>
        </div>
      </TooltipProvider>

      <div className="flex flex-col gap-2.5">
        {withPagination && <DataTablePagination table={table} />}
        {actionBar && (
          <Subscribe
            source={table.atoms.rowSelection}
            selector={() => getVisibleSelectedRows(table).length > 0}
          >
            {(hasSelection) => (hasSelection ? actionBar : null)}
          </Subscribe>
        )}
      </div>
    </div>
  );
}

interface DataTableRowProps<TData extends RowData> {
  row: Row<DataTableFeatures, TData>;
  density: DataTableDensity;
  onRowClick?: (row: TData) => void;
}

function DataTableRow<TData extends RowData>({
  row,
  density,
  onRowClick,
}: DataTableRowProps<TData>) {
  return (
    <Subscribe
      source={row.table.atoms.rowSelection}
      selector={(selection) => selection[row.id] === true}
    >
      {(isSelected) => (
        <TableRow
          data-state={isSelected ? "selected" : undefined}
          className={cn(onRowClick && "cursor-pointer")}
          onClick={onRowClick ? () => onRowClick(row.original) : undefined}
        >
          {row.getVisibleCells().map((cell) => (
            <DataTableCell key={cell.id} cell={cell} density={density} />
          ))}
        </TableRow>
      )}
    </Subscribe>
  );
}

const INTERACTIVE_SELECTOR =
  'button, a, input, select, textarea, [role="button"], [role="menuitem"], [role="checkbox"]';

function isCellTextTruncated(td: HTMLElement): boolean {
  if (td.scrollWidth > td.clientWidth + 1) return true;
  const candidates = td.querySelectorAll<HTMLElement>(
    ".truncate, .line-clamp-1, .line-clamp-2, [data-truncate]",
  );
  for (const el of candidates) {
    if (el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1) {
      return true;
    }
  }
  return false;
}

function DataTableCell<TData extends RowData>({
  cell,
  density,
}: {
  cell: ReturnType<Row<DataTableFeatures, TData>["getVisibleCells"]>[number];
  density: DataTableDensity;
}) {
  const cellRef = React.useRef<HTMLTableCellElement>(null);
  const [open, setOpen] = React.useState(false);
  const pointerOverInteractiveRef = React.useRef(false);

  const tooltipDef = cell.column.columnDef.meta?.cellTooltip;
  const className = cn(
    "bg-card group-hover/row:bg-surface-hover",
    getDensityCellClass(density, false),
    cell.column.columnDef.meta?.align === "right" && "text-right",
    cell.column.columnDef.meta?.align === "center" && "text-center",
  );
  const style = getColumnPinningStyle({
    column: cell.column,
    withBorder: true,
  });

  if (!tooltipDef) {
    return (
      <TableCell className={className} style={style}>
        <FlexRender cell={cell} />
      </TableCell>
    );
  }

  const rawValue = cell.getValue();
  const content =
    typeof tooltipDef === "function"
      ? tooltipDef(cell.row.original, rawValue)
      : rawValue == null || rawValue === ""
        ? null
        : String(rawValue);

  if (content == null || content === "") {
    return (
      <TableCell className={className} style={style}>
        <FlexRender cell={cell} />
      </TableCell>
    );
  }

  const isAutoTruncate = tooltipDef === true;

  return (
    <Tooltip
      open={open}
      onOpenChange={(next) => {
        if (!next) {
          setOpen(false);
          return;
        }
        if (pointerOverInteractiveRef.current) return;
        const td = cellRef.current;
        if (!td) return;
        if (td.querySelector(INTERACTIVE_SELECTOR)) return;
        if (isAutoTruncate && !isCellTextTruncated(td)) return;
        setOpen(true);
      }}
    >
      <TooltipTrigger
        render={
          <TableCell
            ref={cellRef}
            className={className}
            style={style}
            onPointerMove={(event) => {
              const target = event.target;
              pointerOverInteractiveRef.current =
                target instanceof Element &&
                Boolean(target.closest(INTERACTIVE_SELECTOR));
              if (pointerOverInteractiveRef.current && open) {
                setOpen(false);
              }
            }}
            onPointerLeave={() => {
              pointerOverInteractiveRef.current = false;
            }}
          />
        }
      >
        <FlexRender cell={cell} />
      </TooltipTrigger>
      <TooltipContent
        sideOffset={6}
        onClick={(event) => event.stopPropagation()}
        onPointerDown={(event) => event.stopPropagation()}
        className="max-w-md select-text rounded-xl px-3 py-2 text-xs leading-relaxed break-words"
      >
        {content}
      </TooltipContent>
    </Tooltip>
  );
}
