import { PlusCircleIcon, XCircleIcon } from "@phosphor-icons/react";
import { type Column, type RowData, Subscribe } from "@tanstack/react-table";
import * as React from "react";
import { Button } from "../primitives/button";
import { useDirection } from "../primitives/direction";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupInput,
  InputGroupText,
} from "../primitives/input-group";
import { Label } from "../primitives/label";
import { Popover, PopoverContent, PopoverTrigger } from "../primitives/popover";
import { Separator } from "../primitives/separator";
import { Slider } from "../primitives/slider";
import type { DataTableFeatures } from "./lib/features";

interface DataTableSliderFilterProps<TData extends RowData> {
  column: Column<DataTableFeatures, TData, unknown>;
  title?: string;
}

export function DataTableSliderFilter<TData extends RowData>({
  column,
  title,
}: DataTableSliderFilterProps<TData>) {
  return (
    <Subscribe
      source={column.table.atoms.columnFilters}
      selector={() => column.getFilterValue()}
    >
      {(filterValue) => (
        <DataTableSliderFilterContent
          column={column}
          title={title}
          filterValue={filterValue}
        />
      )}
    </Subscribe>
  );
}

function DataTableSliderFilterContent<TData extends RowData>({
  column,
  title,
  filterValue,
}: DataTableSliderFilterProps<TData> & { filterValue: unknown }) {
  const id = React.useId();
  const dir = useDirection();
  const meta = column.columnDef.meta;
  const unit = meta?.unit;

  const { min, max, step } = React.useMemo(() => {
    const defaultRange = meta?.range;
    const faceted = column.getFacetedMinMaxValues();
    const minVal = defaultRange?.[0] ?? faceted?.[0] ?? 0;
    const maxVal = defaultRange?.[1] ?? faceted?.[1] ?? 100;
    const span = Math.max(maxVal - minVal, 1);
    const computedStep =
      span <= 20 ? 1 : span <= 100 ? Math.ceil(span / 20) : Math.ceil(span / 50);
    return { min: minVal, max: maxVal, step: computedStep };
  }, [column, meta?.range]);

  const parsedRange = React.useMemo<[number, number] | null>(() => {
    if (!Array.isArray(filterValue)) return null;
    const lo = filterValue[0] !== "" && filterValue[0] != null ? Number(filterValue[0]) : min;
    const hi = filterValue[1] !== "" && filterValue[1] != null ? Number(filterValue[1]) : max;
    if (!Number.isFinite(lo) || !Number.isFinite(hi)) return null;
    return [lo, hi];
  }, [filterValue, min, max]);

  const rangeValues = parsedRange ?? [min, max];

  const onReset = React.useCallback(
    (event?: React.MouseEvent) => {
      event?.stopPropagation();
      column.setFilterValue(undefined);
    },
    [column],
  );

  const formatValue = (value: number) =>
    value.toLocaleString(undefined, { maximumFractionDigits: 0 });

  return (
    <Popover>
      <PopoverTrigger
        render={
          <Button
            variant="outline"
            size="sm"
            className="border-dashed font-normal"
          />
        }
      >
        {parsedRange ? (
          <span
            role="button"
            tabIndex={0}
            aria-label={`Clear ${title} filter`}
            onClick={onReset}
            onKeyDown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                e.stopPropagation();
                onReset();
              }
            }}
            className="rounded-sm opacity-70 transition-opacity hover:opacity-100 focus-visible:ring-1 focus-visible:ring-ring focus-visible:outline-none"
          >
            <XCircleIcon className="size-3.5" />
          </span>
        ) : (
          <PlusCircleIcon className="size-3.5" />
        )}
        <span>{title}</span>
        {parsedRange && (
          <>
            <Separator
              orientation="vertical"
              className="mx-0.5 data-[orientation=vertical]:h-4"
            />
            <span>
              {formatValue(parsedRange[0])} - {formatValue(parsedRange[1])}
              {unit ? ` ${unit}` : ""}
            </span>
          </>
        )}
      </PopoverTrigger>
      <PopoverContent dir={dir} align="start" className="flex w-auto flex-col gap-4">
        <div className="flex flex-col gap-3">
          <p className="leading-none font-medium text-text-heading">{title}</p>
          <div className="flex items-center gap-3">
            <Label htmlFor={`${id}-from`} className="sr-only">
              From
            </Label>
            <InputGroup className="w-24">
              <InputGroupInput
                id={`${id}-from`}
                type="number"
                inputMode="numeric"
                min={min}
                max={max}
                value={rangeValues[0]}
                onChange={(e) => {
                  const next = Number(e.target.value);
                  if (!Number.isFinite(next)) return;
                  column.setFilterValue([String(next), String(rangeValues[1])]);
                }}
              />
              {unit && (
                <InputGroupAddon align="inline-end">
                  <InputGroupText>{unit}</InputGroupText>
                </InputGroupAddon>
              )}
            </InputGroup>
            <Label htmlFor={`${id}-to`} className="sr-only">
              To
            </Label>
            <InputGroup className="w-24">
              <InputGroupInput
                id={`${id}-to`}
                type="number"
                inputMode="numeric"
                min={min}
                max={max}
                value={rangeValues[1]}
                onChange={(e) => {
                  const next = Number(e.target.value);
                  if (!Number.isFinite(next)) return;
                  column.setFilterValue([String(rangeValues[0]), String(next)]);
                }}
              />
              {unit && (
                <InputGroupAddon align="inline-end">
                  <InputGroupText>{unit}</InputGroupText>
                </InputGroupAddon>
              )}
            </InputGroup>
          </div>
          <Slider
            min={min}
            max={max}
            step={step}
            value={rangeValues}
            onValueChange={(value) => {
              if (Array.isArray(value) && value.length === 2) {
                column.setFilterValue([String(value[0]), String(value[1])]);
              }
            }}
          />
        </div>
        <Button
          aria-label={`Clear ${title} filter`}
          variant="outline"
          size="sm"
          onClick={onReset}
        >
          Clear
        </Button>
      </PopoverContent>
    </Popover>
  );
}
