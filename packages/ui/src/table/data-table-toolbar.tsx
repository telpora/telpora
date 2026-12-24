import { XIcon } from "@phosphor-icons/react";
import {
  type Column,
  type ReactTable,
  type RowData,
  Subscribe,
} from "@tanstack/react-table";
import * as React from "react";
import { cn } from "../lib/cn";
import { Button } from "../primitives/button";
import { Input } from "../primitives/input";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupInput,
  InputGroupText,
} from "../primitives/input-group";
import { DataTableDateFilter } from "./data-table-date-filter";
import { DataTableFacetedFilter } from "./data-table-faceted-filter";
import { DataTableFilterMenu } from "./data-table-filter-menu";
import { DataTableSliderFilter } from "./data-table-slider-filter";
import { DataTableSortMenu } from "./data-table-sort-menu";
import { DataTableViewOptions } from "./data-table-view-options";
import type { DataTableFeatures } from "./lib/features";
import type { ToolbarAction } from "./lib/types";
import { getColumnSelectOptions, getFilterVariant } from "./lib/utils";

export interface DataTableToolbarProps<TData extends RowData> extends React.ComponentProps<"div"> {
  table: ReactTable<DataTableFeatures, TData, unknown>;
  globalFilterPlaceholder?: string;
  toolbarActions?: ToolbarAction[];
  withFilterMenu?: boolean;
  withSortMenu?: boolean;
  withViewOptions?: boolean;
  columnLabels?: Record<string, string>;
  onReset?: () => void;
}

/**
 * Unified DataTableToolbar (D34):
 * Combines global search, inline quick-filter controls, AND the full 13-operator
 * DataTableFilterMenu ("Filter [N]") on the EXACT same columnFilters + joinOperator
 * state — zero basic vs advanced mode split.
 */
export function DataTableToolbar<TData extends RowData>({
  table,
  globalFilterPlaceholder = "Search...",
  toolbarActions,
  withFilterMenu = true,
  withSortMenu = true,
  withViewOptions = true,
  columnLabels,
  onReset: onResetProp,
  children,
  className,
  ...props
}: DataTableToolbarProps<TData>) {
  const quickFilterColumns = React.useMemo(
    () =>
      table
        .getAllColumns()
        .filter(
          (column) =>
            column.getCanFilter() && column.columnDef.meta?.quickFilter !== false,
        ),
    [table],
  );

  const hasAnyFilterable = React.useMemo(
    () => table.getAllColumns().some((column) => column.getCanFilter()),
    [table],
  );

  const hasAnySortable = React.useMemo(
    () => table.getAllColumns().some((column) => column.getCanSort()),
    [table],
  );

  function onReset() {
    if (onResetProp) {
      onResetProp();
      return;
    }
    table.resetColumnFilters(true);
    table.resetJoinOperator(true);
    table.setGlobalFilter("");
  }

  return (
    <div
      role="toolbar"
      aria-orientation="horizontal"
      data-slot="data-table-toolbar"
      className={cn(
        "flex w-full items-start justify-between gap-2 p-1",
        className,
      )}
      {...props}
    >
      <div className="flex flex-1 flex-wrap items-center gap-2">
        {table.options.enableGlobalFilter !== false && (
          <Subscribe
            source={table.atoms.globalFilter}
            selector={(globalFilter: unknown) =>
              readFilterInputValue(globalFilter)
            }
          >
            {(globalFilter: string) => (
              <Input
                aria-label={globalFilterPlaceholder}
                placeholder={globalFilterPlaceholder}
                value={globalFilter}
                onChange={(event) => table.setGlobalFilter(event.target.value)}
                className="h-8 w-40 rounded-lg px-2.5 text-xs lg:w-56"
              />
            )}
          </Subscribe>
        )}

        {quickFilterColumns.map((column) => (
          <DataTableToolbarFilter key={column.id} column={column} />
        ))}

        {withFilterMenu && hasAnyFilterable && (
          <DataTableFilterMenu table={table} align="start" />
        )}

        <Subscribe
          source={table.store}
          selector={(state) =>
            (state.columnFilters?.length ?? 0) > 0 ||
            Boolean(state.globalFilter && String(state.globalFilter).trim() !== "")
          }
        >
          {(isFiltered: boolean) =>
            isFiltered ? (
              <Button
                aria-label="Reset filters"
                variant="outline"
                size="sm"
                className="border-dashed font-normal"
                onClick={onReset}
              >
                <XIcon className="size-3.5" />
                Reset
              </Button>
            ) : null
          }
        </Subscribe>
      </div>

      <div className="flex shrink-0 items-center gap-2">
        {toolbarActions?.map((action, index) => {
          const Icon = action.icon;
          if (action.href) {
            return (
              <Button
                key={index}
                variant={action.variant ?? "outline"}
                size="sm"
                render={<a href={action.href} />}
                nativeButton={false}
              >
                {Icon && <Icon className="size-3.5" />}
                <span>{action.label}</span>
              </Button>
            );
          }
          return (
            <Button
              key={index}
              variant={action.variant ?? "outline"}
              size="sm"
              onClick={action.onClick}
            >
              {Icon && <Icon className="size-3.5" />}
              <span>{action.label}</span>
            </Button>
          );
        })}
        {children}
        {withSortMenu && hasAnySortable && (
          <DataTableSortMenu
            table={table}
            columnLabels={columnLabels}
            align="end"
          />
        )}
        {withViewOptions && <DataTableViewOptions table={table} align="end" />}
      </div>
    </div>
  );
}

interface DataTableToolbarFilterProps<TData extends RowData> {
  column: Column<DataTableFeatures, TData>;
}

function DataTableToolbarFilter<TData extends RowData>({
  column,
}: DataTableToolbarFilterProps<TData>) {
  const columnMeta = column.columnDef.meta;
  if (!columnMeta?.variant) return null;

  const title = columnMeta.label ?? column.id;
  const placeholder = columnMeta.placeholder ?? title;
  const filterVariant = getFilterVariant(columnMeta);

  switch (filterVariant) {
    case "text":
      return (
        <DataTableFilterInput
          column={column}
          placeholder={placeholder}
          className="h-8 w-36 rounded-lg px-2.5 text-xs lg:w-48"
        />
      );

    case "number":
      return (
        <DataTableFilterInput
          column={column}
          type="number"
          inputMode="numeric"
          placeholder={placeholder}
          unit={columnMeta.unit}
          className="h-8 w-28 rounded-lg px-2.5 text-xs"
        />
      );

    case "range":
      return <DataTableSliderFilter column={column} title={title} />;

    case "date":
    case "dateRange":
      return (
        <DataTableDateFilter
          column={column}
          title={title}
          multiple={filterVariant === "dateRange"}
        />
      );

    case "select":
    case "multiSelect":
      return (
        <DataTableFacetedFilter
          column={column}
          title={title}
          options={getColumnSelectOptions(columnMeta)}
          multiple={filterVariant === "multiSelect"}
        />
      );

    case "boolean":
      return (
        <DataTableFacetedFilter
          column={column}
          title={title}
          options={getColumnSelectOptions(columnMeta)}
          multiple={false}
        />
      );

    default:
      return null;
  }
}

interface DataTableFilterInputProps<TData extends RowData> extends Omit<
  React.ComponentProps<"input">,
  "value" | "onChange"
> {
  column: Column<DataTableFeatures, TData>;
  unit?: string;
}

function DataTableFilterInput<TData extends RowData>({
  column,
  type = "text",
  unit,
  className,
  ...props
}: DataTableFilterInputProps<TData>) {
  return (
    <Subscribe
      source={column.table.atoms.columnFilters}
      selector={() => readFilterInputValue(column.getFilterValue())}
    >
      {(value: string) => {
        const inputProps = {
          type,
          ...props,
          value,
          onChange: (event: React.ChangeEvent<HTMLInputElement>) =>
            column.setFilterValue(event.target.value || undefined),
        };

        if (!unit) {
          return <Input {...inputProps} className={cn(className)} />;
        }

        return (
          <InputGroup className={cn("w-28", className)}>
            <InputGroupInput {...inputProps} />
            <InputGroupAddon align="inline-end">
              <InputGroupText>{unit}</InputGroupText>
            </InputGroupAddon>
          </InputGroup>
        );
      }}
    </Subscribe>
  );
}

function readFilterInputValue(value: unknown): string {
  if (typeof value === "string" || typeof value === "number") {
    return String(value);
  }
  if (Array.isArray(value)) {
    return value.join(",");
  }
  return "";
}
