import type { Column, RowData } from "@tanstack/react-table";
import * as React from "react";
import { cn } from "../lib/cn";
import { Input } from "../primitives/input";
import type { DataTableFeatures } from "./lib/features";
import type { ColumnFilterItem } from "./lib/types";

interface DataTableRangeFilterProps<TData extends RowData> extends React.ComponentProps<"div"> {
  filter: ColumnFilterItem;
  column: Column<DataTableFeatures, TData>;
  inputId: string;
  onFilterUpdate: (
    filterId: string,
    updates: Partial<Omit<ColumnFilterItem, "filterId">>,
  ) => void;
}

export function DataTableRangeFilter<TData extends RowData>({
  filter,
  column,
  inputId,
  onFilterUpdate,
  className,
  ...props
}: DataTableRangeFilterProps<TData>) {
  const meta = column.columnDef.meta;

  const [min, max] = React.useMemo(() => {
    const range = meta?.range;
    if (range) return range;
    const values = column.getFacetedMinMaxValues();
    if (!values) return [0, 100];
    return [values[0], values[1]];
  }, [column, meta?.range]);

  const value = Array.isArray(filter.value)
    ? filter.value
    : [filter.value, ""];

  const onRangeValueChange = React.useCallback(
    (nextValue: string, isMin: boolean) => {
      const next: [string, string] = isMin
        ? [nextValue, value[1] ?? ""]
        : [value[0] ?? "", nextValue];
      onFilterUpdate(filter.filterId, { value: next });
    },
    [filter.filterId, onFilterUpdate, value],
  );

  return (
    <div
      data-slot="range"
      className={cn("flex w-full items-center gap-2", className)}
      {...props}
    >
      <Input
        id={`${inputId}-min`}
        type="number"
        aria-label={`${meta?.label ?? column.id} minimum value`}
        aria-valuemin={min}
        aria-valuemax={max}
        data-slot="range-min"
        inputMode="numeric"
        placeholder={min.toString()}
        min={min}
        max={max}
        className="h-8 w-full rounded-lg px-2.5 text-xs"
        value={value[0] ?? ""}
        onChange={(event) => onRangeValueChange(event.target.value, true)}
      />
      <span className="sr-only shrink-0 text-text-muted">to</span>
      <Input
        id={`${inputId}-max`}
        type="number"
        aria-label={`${meta?.label ?? column.id} maximum value`}
        aria-valuemin={min}
        aria-valuemax={max}
        data-slot="range-max"
        inputMode="numeric"
        placeholder={max.toString()}
        min={min}
        max={max}
        className="h-8 w-full rounded-lg px-2.5 text-xs"
        value={value[1] ?? ""}
        onChange={(event) => onRangeValueChange(event.target.value, false)}
      />
    </div>
  );
}
