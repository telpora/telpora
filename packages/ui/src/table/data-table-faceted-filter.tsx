import { PlusCircleIcon, XCircleIcon } from "@phosphor-icons/react";
import { type Column, type RowData, Subscribe } from "@tanstack/react-table";
import * as React from "react";
import { Badge } from "../primitives/badge";
import { Button } from "../primitives/button";
import { useDirection } from "../primitives/direction";
import {
  Faceted,
  FacetedClear,
  FacetedContent,
  FacetedEmpty,
  FacetedGroup,
  FacetedInput,
  FacetedItem,
  FacetedItemIndicator,
  FacetedList,
  FacetedTrigger,
} from "../primitives/faceted";
import { Separator } from "../primitives/separator";
import type { DataTableFeatures } from "./lib/features";
import type { Option } from "./lib/types";

interface DataTableFacetedFilterProps<TData extends RowData, TValue> {
  column?: Column<DataTableFeatures, TData, TValue>;
  title?: string;
  options: Option[];
  multiple?: boolean;
}

export function DataTableFacetedFilter<TData extends RowData, TValue>({
  column,
  title,
  options,
  multiple,
}: DataTableFacetedFilterProps<TData, TValue>) {
  if (!column) return null;

  return (
    <Subscribe
      source={column.table.atoms.columnFilters}
      selector={() => column.getFilterValue()}
    >
      {(filterValue) => (
        <DataTableFacetedFilterContent
          column={column}
          title={title}
          options={options}
          multiple={multiple}
          filterValue={filterValue}
        />
      )}
    </Subscribe>
  );
}

interface DataTableFacetedFilterContentProps<TData extends RowData, TValue> {
  column: Column<DataTableFeatures, TData, TValue>;
  title?: string;
  options: Option[];
  multiple?: boolean;
  filterValue: unknown;
}

function DataTableFacetedFilterContent<TData extends RowData, TValue>({
  column,
  title,
  options,
  multiple,
  filterValue,
}: DataTableFacetedFilterContentProps<TData, TValue>) {
  const [open, setOpen] = React.useState(false);
  const dir = useDirection();

  const selectedValues = React.useMemo(() => {
    if (Array.isArray(filterValue)) {
      return filterValue.map((v) => String(v)).filter(Boolean);
    }
    if (typeof filterValue === "string" && filterValue !== "") {
      return [filterValue];
    }
    return [];
  }, [filterValue]);

  const showClientCounts = column.columnDef.meta?.showCounts === true;
  const facetedUniqueValues = showClientCounts
    ? column.getFacetedUniqueValues()
    : undefined;

  const onValueChange = React.useCallback(
    (value: string | string[] | undefined) => {
      if (multiple) {
        const list = Array.isArray(value) ? value : value ? [value] : [];
        column.setFilterValue(list.length > 0 ? list : undefined);
      } else {
        const single = Array.isArray(value) ? value[0] : value;
        column.setFilterValue(single || undefined);
      }
    },
    [column, multiple],
  );

  const onReset = React.useCallback(
    (event?: React.MouseEvent) => {
      event?.stopPropagation();
      column.setFilterValue(undefined);
    },
    [column],
  );

  const selectedOptions = React.useMemo(
    () => options.filter((opt) => selectedValues.includes(opt.value)),
    [options, selectedValues],
  );

  return (
    <Faceted
      open={open}
      onOpenChange={setOpen}
      value={multiple ? selectedValues : (selectedValues[0] ?? undefined)}
      onValueChange={onValueChange}
      items={options}
      multiple={multiple}
    >
      <FacetedTrigger
        render={
          <Button
            variant="outline"
            size="sm"
            className="border-dashed font-normal"
          />
        }
      >
        {selectedValues.length > 0 ? (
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
        {selectedValues.length > 0 && (
          <>
            <Separator
              orientation="vertical"
              className="mx-0.5 data-[orientation=vertical]:h-4"
            />
            <Badge
              variant="secondary"
              className="rounded-sm px-1 font-normal lg:hidden"
            >
              {selectedValues.length}
            </Badge>
            <div className="hidden items-center gap-1 lg:flex">
              {selectedValues.length > 2 ? (
                <Badge
                  variant="secondary"
                  className="rounded-sm px-1 font-normal"
                >
                  {selectedValues.length} selected
                </Badge>
              ) : (
                selectedOptions.map((option) => (
                  <Badge
                    variant="secondary"
                    key={option.value}
                    className="rounded-sm px-1 font-normal"
                  >
                    {option.label}
                  </Badge>
                ))
              )}
            </div>
          </>
        )}
      </FacetedTrigger>
      <FacetedContent dir={dir} align="start" className="w-52">
        <FacetedInput placeholder={title} />
        <FacetedList>
          <FacetedEmpty>No results found.</FacetedEmpty>
          <FacetedGroup>
            {options.map((option) => {
              // Facet counts OFF by default everywhere (D34):
              // Show ONLY when backend sent option.count (opted in via ->withCounts())
              // or client column explicitly opted in via meta.showCounts = true.
              const count =
                option.count !== undefined
                  ? option.count
                  : showClientCounts
                    ? facetedUniqueValues?.get(option.value)
                    : undefined;

              return (
                <FacetedItem key={option.value} value={option.value}>
                  {option.icon && <option.icon />}
                  <bdi className="flex-1 truncate">{option.label}</bdi>
                  <FacetedItemIndicator>{count}</FacetedItemIndicator>
                </FacetedItem>
              );
            })}
          </FacetedGroup>
          <FacetedClear>Clear filters</FacetedClear>
        </FacetedList>
      </FacetedContent>
    </Faceted>
  );
}
