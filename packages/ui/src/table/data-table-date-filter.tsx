import { CalendarIcon, XCircleIcon } from "@phosphor-icons/react";
import { type Column, type RowData, Subscribe } from "@tanstack/react-table";
import * as React from "react";
import type { DateRange } from "react-day-picker";
import { Button } from "../primitives/button";
import { Calendar } from "../primitives/calendar";
import { useDirection } from "../primitives/direction";
import { Popover, PopoverContent, PopoverTrigger } from "../primitives/popover";
import { Separator } from "../primitives/separator";
import type { DataTableFeatures } from "./lib/features";
import {
  formatUtcDate,
  fromUtcDayTimestamp,
  toUtcDayTimestamp,
} from "./lib/utils";

interface DataTableDateFilterProps<TData extends RowData> {
  column: Column<DataTableFeatures, TData, unknown>;
  title?: string;
  multiple?: boolean;
}

export function DataTableDateFilter<TData extends RowData>({
  column,
  title,
  multiple,
}: DataTableDateFilterProps<TData>) {
  return (
    <Subscribe
      source={column.table.atoms.columnFilters}
      selector={() => column.getFilterValue()}
    >
      {(filterValue) => (
        <DataTableDateFilterContent
          column={column}
          title={title}
          multiple={multiple}
          filterValue={filterValue}
        />
      )}
    </Subscribe>
  );
}

function DataTableDateFilterContent<TData extends RowData>({
  column,
  title,
  multiple,
  filterValue,
}: DataTableDateFilterProps<TData> & { filterValue: unknown }) {
  const dir = useDirection();
  const [open, setOpen] = React.useState(false);

  const selectedDates = React.useMemo<{
    from: Date | undefined;
    to: Date | undefined;
  }>(() => {
    if (Array.isArray(filterValue)) {
      return {
        from: fromUtcDayTimestamp(filterValue[0] as string | undefined),
        to: fromUtcDayTimestamp(filterValue[1] as string | undefined),
      };
    }
    const single = fromUtcDayTimestamp(filterValue as string | undefined);
    return { from: single, to: undefined };
  }, [filterValue]);

  const hasValue = Boolean(selectedDates.from || selectedDates.to);

  const onReset = React.useCallback(
    (event?: React.MouseEvent) => {
      event?.stopPropagation();
      column.setFilterValue(undefined);
    },
    [column],
  );

  const onSelectRange = React.useCallback(
    (range: DateRange | undefined) => {
      if (!range || (!range.from && !range.to)) {
        column.setFilterValue(undefined);
        return;
      }
      column.setFilterValue([
        toUtcDayTimestamp(range.from),
        toUtcDayTimestamp(range.to),
      ]);
    },
    [column],
  );

  const onSelectSingle = React.useCallback(
    (date: Date | undefined) => {
      if (!date) {
        column.setFilterValue(undefined);
      } else {
        column.setFilterValue(toUtcDayTimestamp(date));
      }
      setOpen(false);
    },
    [column],
  );

  const label = React.useMemo(() => {
    if (multiple) {
      if (selectedDates.from && selectedDates.to) {
        return `${formatUtcDate(selectedDates.from)} - ${formatUtcDate(selectedDates.to)}`;
      }
      if (selectedDates.from) return formatUtcDate(selectedDates.from);
      return null;
    }
    return selectedDates.from ? formatUtcDate(selectedDates.from) : null;
  }, [multiple, selectedDates]);

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger
        render={
          <Button
            variant="outline"
            size="sm"
            className="border-dashed font-normal"
          />
        }
      >
        {hasValue ? (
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
          <CalendarIcon className="size-3.5" />
        )}
        <span className="flex items-center gap-1.5">
          <span>{title}</span>
          {label && (
            <>
              <Separator
                orientation="vertical"
                className="mx-0.5 data-[orientation=vertical]:h-4"
              />
              <span>{label}</span>
            </>
          )}
        </span>
      </PopoverTrigger>
      <PopoverContent dir={dir} align="start" className="w-auto p-0">
        {multiple ? (
          <Calendar
            autoFocus
            captionLayout="dropdown"
            timeZone="UTC"
            mode="range"
            selected={selectedDates}
            onSelect={onSelectRange}
          />
        ) : (
          <Calendar
            autoFocus
            captionLayout="dropdown"
            timeZone="UTC"
            mode="single"
            selected={selectedDates.from}
            onSelect={onSelectSingle}
          />
        )}
      </PopoverContent>
    </Popover>
  );
}
