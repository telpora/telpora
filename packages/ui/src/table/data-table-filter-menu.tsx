import {
  CalendarIcon,
  CaretUpDownIcon,
  DotsSixVerticalIcon,
  ListIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import {
  type Column,
  type ReactTable,
  type RowData,
  Subscribe,
} from "@tanstack/react-table";
import * as React from "react";
import { cn } from "../lib/cn";
import { Badge } from "../primitives/badge";
import { Button } from "../primitives/button";
import { Calendar } from "../primitives/calendar";
import { useDirection } from "../primitives/direction";
import {
  Faceted,
  FacetedContent,
  FacetedEmpty,
  FacetedGroup,
  FacetedInput,
  FacetedItem,
  FacetedItemIndicator,
  FacetedList,
  FacetedTrigger,
  FacetedValue,
} from "../primitives/faceted";
import { Input } from "../primitives/input";
import { Popover, PopoverContent, PopoverTrigger } from "../primitives/popover";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../primitives/select";
import {
  Sortable,
  SortableContent,
  SortableItem,
  SortableItemHandle,
  SortableOverlay,
} from "../primitives/sortable";
import { DataTableRangeFilter } from "./data-table-range-filter";
import type { DataTableFeatures } from "./lib/features";
import type {
  ColumnFilterItem,
  FilterOperator,
  JoinOperator,
} from "./lib/types";
import {
  asFilterItems,
  formatUtcDate,
  fromUtcDayTimestamp,
  generateFilterId,
  getColumnSelectOptions,
  getDefaultFilterOperator,
  getFilterOperators,
  getFilterVariant,
  getIsValuelessOperator,
  JOIN_OPERATORS,
  toUtcDayTimestamp,
} from "./lib/utils";

const FILTER_SHORTCUT_KEY = "f";
const REMOVE_FILTER_SHORTCUTS = new Set(["backspace", "delete"]);

interface DataTableFilterMenuProps<TData extends RowData> extends React.ComponentProps<
  typeof PopoverContent
> {
  table: ReactTable<DataTableFeatures, TData, unknown>;
  disabled?: boolean;
}

export function DataTableFilterMenu<TData extends RowData>({
  table,
  disabled,
  ...props
}: DataTableFilterMenuProps<TData>) {
  return (
    <Subscribe
      source={table.store}
      selector={(state) => ({
        filters: asFilterItems(state.columnFilters ?? []),
        joinOperator: state.joinOperator ?? "and",
      })}
    >
      {({ filters, joinOperator }) => (
        <DataTableFilterMenuContent
          table={table}
          filters={filters}
          joinOperator={joinOperator}
          disabled={disabled}
          {...props}
        />
      )}
    </Subscribe>
  );
}

interface DataTableFilterMenuContentProps<TData extends RowData> extends DataTableFilterMenuProps<TData> {
  filters: ColumnFilterItem[];
  joinOperator: JoinOperator;
}

function DataTableFilterMenuContent<TData extends RowData>({
  table,
  filters,
  joinOperator,
  disabled,
  ...props
}: DataTableFilterMenuContentProps<TData>) {
  const dir = useDirection();
  const id = React.useId();
  const labelId = React.useId();
  const descriptionId = React.useId();
  const [open, setOpen] = React.useState(false);

  const columns = React.useMemo(
    () => table.getAllColumns().filter((column) => column.getCanFilter()),
    [table],
  );

  const onFilterAdd = React.useCallback(() => {
    const column = columns[0];
    if (!column) return;

    const variant = getFilterVariant(column.columnDef.meta);
    const operator = getDefaultFilterOperator(
      variant,
      column.columnDef.meta?.operators,
    );

    table.addColumnFilter({
      id: column.id,
      value: operator === "isBetween" ? ["", ""] : operator === "inArray" ? [] : "",
      variant,
      operator,
      filterId: generateFilterId(column.id),
    });
  }, [columns, table]);

  const onFilterUpdate = React.useCallback(
    (
      filterId: string,
      updates: Partial<Omit<ColumnFilterItem, "filterId">>,
    ) => {
      table.updateColumnFilter(filterId, updates);
    },
    [table],
  );

  const onFilterRemove = React.useCallback(
    (filterId: string) => {
      table.removeColumnFilter(filterId);
    },
    [table],
  );

  const onFiltersReset = React.useCallback(() => {
    table.resetColumnFilters(true);
    table.resetJoinOperator(true);
  }, [table]);

  React.useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (
        event.target instanceof HTMLInputElement ||
        event.target instanceof HTMLTextAreaElement ||
        (event.target instanceof HTMLElement &&
          event.target.contentEditable === "true")
      ) {
        return;
      }

      if (
        event.key.toLowerCase() === FILTER_SHORTCUT_KEY &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.altKey
      ) {
        event.preventDefault();
        if (event.shiftKey) {
          const last = filters[filters.length - 1];
          if (last) onFilterRemove(last.filterId);
        } else {
          setOpen((prev) => !prev);
        }
      }
    }

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [filters, onFilterRemove]);

  const onTriggerKeyDown = React.useCallback(
    (event: React.KeyboardEvent<HTMLButtonElement>) => {
      if (
        REMOVE_FILTER_SHORTCUTS.has(event.key.toLowerCase()) &&
        filters.length > 0
      ) {
        event.preventDefault();
        onFiltersReset();
      }
    },
    [filters.length, onFiltersReset],
  );

  if (columns.length === 0) return null;

  return (
    <Sortable
      value={filters}
      onValueChange={(next) =>
        table.setColumnFilters(
          next as unknown as Parameters<typeof table.setColumnFilters>[0],
        )
      }
      getItemValue={(item) => item.filterId}
      getItemLabel={(item) => {
        const col = columns.find((c) => c.id === item.id);
        return col?.columnDef.meta?.label ?? item.id;
      }}
    >
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger
          render={
            <Button
              variant="outline"
              size="sm"
              className="font-normal"
              disabled={disabled}
              onKeyDown={onTriggerKeyDown}
            />
          }
        >
          <ListIcon className="size-3.5 text-text-muted" />
          Filter
          {filters.length > 0 && (
            <Badge
              variant="secondary"
              className="h-[18px] rounded-[4px] px-1 font-mono text-[10.5px] font-normal"
            >
              {filters.length}
            </Badge>
          )}
        </PopoverTrigger>
        <PopoverContent
          dir={dir}
          aria-labelledby={labelId}
          aria-describedby={descriptionId}
          className="flex w-full max-w-(--available-width) flex-col gap-3.5 p-4 sm:min-w-[460px]"
          {...props}
        >
          <div className="flex flex-col gap-1">
            <h4 id={labelId} className="leading-none font-medium text-text-heading">
              {filters.length > 0 ? "Filters" : "No filters applied"}
            </h4>
            <p
              id={descriptionId}
              className={cn(
                "text-xs text-text-muted",
                filters.length > 0 && "sr-only",
              )}
            >
              {filters.length > 0
                ? "Modify filters to refine your rows."
                : "Add filters to refine your rows."}
            </p>
          </div>

          {filters.length > 0 && (
            <SortableContent
              render={
                <ul className="flex max-h-[320px] flex-col gap-2 overflow-y-auto p-1" />
              }
            >
              {filters.map((filter, index) => (
                <DataTableFilterItem
                  key={filter.filterId}
                  filter={filter}
                  index={index}
                  filterItemId={`${id}-filter-${filter.filterId}`}
                  joinOperator={joinOperator}
                  setJoinOperator={(next) => table.setJoinOperator(next)}
                  columns={columns}
                  onFilterUpdate={onFilterUpdate}
                  onFilterRemove={onFilterRemove}
                />
              ))}
            </SortableContent>
          )}

          <div className="flex w-full items-center gap-2">
            <Button size="sm" onClick={onFilterAdd}>
              Add filter
            </Button>
            {filters.length > 0 && (
              <Button variant="outline" size="sm" onClick={onFiltersReset}>
                Reset filters
              </Button>
            )}
          </div>
        </PopoverContent>
      </Popover>
      <SortableOverlay>
        <div className="flex items-center gap-2">
          <div className="h-8 min-w-[72px] rounded-lg bg-primary/10" />
          <div className="h-8 w-32 rounded-lg bg-primary/10" />
          <div className="h-8 w-32 rounded-lg bg-primary/10" />
          <div className="h-8 min-w-36 flex-1 rounded-lg bg-primary/10" />
          <div className="size-8 shrink-0 rounded-lg bg-primary/10" />
          <div className="size-8 shrink-0 rounded-lg bg-primary/10" />
        </div>
      </SortableOverlay>
    </Sortable>
  );
}

interface DataTableFilterItemProps<TData extends RowData> {
  filter: ColumnFilterItem;
  index: number;
  filterItemId: string;
  joinOperator: JoinOperator;
  setJoinOperator: (value: JoinOperator) => void;
  columns: Column<DataTableFeatures, TData>[];
  onFilterUpdate: (
    filterId: string,
    updates: Partial<Omit<ColumnFilterItem, "filterId">>,
  ) => void;
  onFilterRemove: (filterId: string) => void;
}

function DataTableFilterItem<TData extends RowData>({
  filter,
  index,
  filterItemId,
  joinOperator,
  setJoinOperator,
  columns,
  onFilterUpdate,
  onFilterRemove,
}: DataTableFilterItemProps<TData>) {
  const dir = useDirection();
  const [showFieldSelector, setShowFieldSelector] = React.useState(false);
  const [showValueSelector, setShowValueSelector] = React.useState(false);

  const column = columns.find((col) => col.id === filter.id);
  if (!column) return null;

  const joinOperatorListboxId = `${filterItemId}-join-operator-listbox`;
  const fieldListboxId = `${filterItemId}-field-listbox`;
  const operatorListboxId = `${filterItemId}-operator-listbox`;
  const inputId = `${filterItemId}-input`;

  const columnMeta = column.columnDef.meta;
  const filterOperators = getFilterOperators(
    filter.variant,
    columnMeta?.operators,
  );

  const onItemKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (
      event.target instanceof HTMLInputElement ||
      event.target instanceof HTMLTextAreaElement
    ) {
      return;
    }
    if (showFieldSelector || showValueSelector) return;

    if (REMOVE_FILTER_SHORTCUTS.has(event.key.toLowerCase())) {
      event.preventDefault();
      onFilterRemove(filter.filterId);
    }
  };

  return (
    <SortableItem
      value={filter.filterId}
      render={<li />}
      onKeyDown={onItemKeyDown}
    >
      <div className="flex items-center gap-2">
        <div className="min-w-[72px] text-center">
          {index === 0 ? (
            <span className="text-xs text-text-muted">Where</span>
          ) : index === 1 ? (
            <Select
              value={joinOperator}
              onValueChange={(value) => {
                if (value === "and" || value === "or") setJoinOperator(value);
              }}
            >
              <SelectTrigger
                aria-label="Select join operator"
                aria-controls={joinOperatorListboxId}
                size="sm"
                className="w-full lowercase"
              >
                <SelectValue>{joinOperator}</SelectValue>
              </SelectTrigger>
              <SelectContent
                dir={dir}
                id={joinOperatorListboxId}
                className="min-w-20 lowercase"
              >
                <SelectGroup>
                  {JOIN_OPERATORS.map((op) => (
                    <SelectItem key={op} value={op}>
                      {op}
                    </SelectItem>
                  ))}
                </SelectGroup>
              </SelectContent>
            </Select>
          ) : (
            <span className="text-xs text-text-muted lowercase">
              {joinOperator}
            </span>
          )}
        </div>

        <Faceted
          open={showFieldSelector}
          onOpenChange={setShowFieldSelector}
          value={filter.id}
          onValueChange={(value) => {
            if (typeof value !== "string" || !value) return;
            const nextCol = columns.find((col) => col.id === value);
            if (!nextCol) return;
            const nextVariant = getFilterVariant(nextCol.columnDef.meta);
            const nextOp = getDefaultFilterOperator(
              nextVariant,
              nextCol.columnDef.meta?.operators,
            );
            onFilterUpdate(filter.filterId, {
              id: value,
              variant: nextVariant,
              operator: nextOp,
              value:
                nextOp === "isBetween"
                  ? ["", ""]
                  : nextOp === "inArray" || nextOp === "notInArray"
                    ? []
                    : "",
            });
          }}
        >
          <FacetedTrigger
            render={
              <Button
                aria-controls={fieldListboxId}
                variant="outline"
                size="sm"
                className="w-32 justify-between font-normal"
              />
            }
          >
            <span className="truncate">
              {columnMeta?.label ?? column.id}
            </span>
            <CaretUpDownIcon className="size-3.5 opacity-50" />
          </FacetedTrigger>
          <FacetedContent
            dir={dir}
            id={fieldListboxId}
            className="w-44 origin-(--transform-origin)"
          >
            <FacetedInput placeholder="Search fields..." />
            <FacetedList>
              <FacetedEmpty>No fields found.</FacetedEmpty>
              <FacetedGroup>
                {columns.map((col) => (
                  <FacetedItem key={col.id} value={col.id}>
                    <bdi className="truncate">
                      {col.columnDef.meta?.label ?? col.id}
                    </bdi>
                    <FacetedItemIndicator />
                  </FacetedItem>
                ))}
              </FacetedGroup>
            </FacetedList>
          </FacetedContent>
        </Faceted>

        <Select
          value={filter.operator}
          onValueChange={(value) => {
            if (!value) return;
            const op = value as FilterOperator;
            onFilterUpdate(filter.filterId, {
              operator: op,
              value: getIsValuelessOperator(op)
                ? ""
                : op === "isBetween"
                  ? Array.isArray(filter.value)
                    ? filter.value
                    : [filter.value, ""]
                  : op === "inArray" || op === "notInArray"
                    ? Array.isArray(filter.value)
                      ? filter.value
                      : filter.value
                        ? [filter.value]
                        : []
                    : Array.isArray(filter.value)
                      ? (filter.value[0] ?? "")
                      : filter.value,
            });
          }}
        >
          <SelectTrigger
            aria-controls={operatorListboxId}
            size="sm"
            className="w-36 lowercase"
          >
            <SelectValue>
              {filterOperators.find((op) => op.value === filter.operator)
                ?.label ?? filter.operator}
            </SelectValue>
          </SelectTrigger>
          <SelectContent
            dir={dir}
            id={operatorListboxId}
            className="min-w-36 origin-(--transform-origin)"
          >
            <SelectGroup>
              {filterOperators.map((operator) => (
                <SelectItem
                  key={operator.value}
                  value={operator.value}
                  className="lowercase"
                >
                  {operator.label}
                </SelectItem>
              ))}
            </SelectGroup>
          </SelectContent>
        </Select>

        <div className="min-w-36 flex-1">
          <FilterValueInput
            filter={filter}
            column={column}
            inputId={inputId}
            open={showValueSelector}
            onOpenChange={setShowValueSelector}
            onFilterUpdate={onFilterUpdate}
          />
        </div>

        <Button
          aria-label={`Remove ${columnMeta?.label ?? column.id} filter`}
          variant="outline"
          size="icon-sm"
          className="shrink-0"
          onClick={() => onFilterRemove(filter.filterId)}
        >
          <TrashIcon />
        </Button>

        <SortableItemHandle
          render={
            <Button
              aria-label={`Reorder ${columnMeta?.label ?? column.id} filter`}
              variant="outline"
              size="icon-sm"
              className="shrink-0"
            />
          }
        >
          <DotsSixVerticalIcon />
        </SortableItemHandle>
      </div>
    </SortableItem>
  );
}

interface FilterValueInputProps<TData extends RowData> {
  filter: ColumnFilterItem;
  column: Column<DataTableFeatures, TData>;
  inputId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onFilterUpdate: (
    filterId: string,
    updates: Partial<Omit<ColumnFilterItem, "filterId">>,
  ) => void;
}

function FilterValueInput<TData extends RowData>({
  filter,
  column,
  inputId,
  open,
  onOpenChange,
  onFilterUpdate,
}: FilterValueInputProps<TData>) {
  const dir = useDirection();
  const columnMeta = column.columnDef.meta;

  if (getIsValuelessOperator(filter.operator)) {
    return (
      <div
        id={inputId}
        role="status"
        aria-label={`${columnMeta?.label ?? column.id} filter is ${filter.operator === "isEmpty" ? "empty" : "not empty"}`}
        className="h-8 w-full rounded-lg border border-dashed border-border bg-transparent"
      />
    );
  }

  switch (filter.variant) {
    case "text":
    case "number":
    case "range": {
      const isNumber =
        filter.variant === "number" || filter.variant === "range";

      if (filter.operator === "isBetween") {
        return (
          <DataTableRangeFilter
            filter={filter}
            column={column}
            inputId={inputId}
            onFilterUpdate={onFilterUpdate}
          />
        );
      }

      return (
        <Input
          id={inputId}
          type={isNumber ? "number" : "text"}
          inputMode={isNumber ? "numeric" : undefined}
          aria-label={`${columnMeta?.label ?? column.id} filter value`}
          placeholder={columnMeta?.placeholder ?? "Enter a value..."}
          className="h-8 w-full rounded-lg px-2.5 text-xs"
          value={typeof filter.value === "string" ? filter.value : ""}
          onChange={(event) =>
            onFilterUpdate(filter.filterId, { value: event.target.value })
          }
        />
      );
    }

    case "boolean": {
      const val = typeof filter.value === "string" ? filter.value : "";
      return (
        <Select
          value={val}
          onValueChange={(next) => {
            if (next != null) onFilterUpdate(filter.filterId, { value: next });
          }}
        >
          <SelectTrigger
            id={inputId}
            aria-label={`${columnMeta?.label ?? column.id} boolean filter`}
            size="sm"
            className="w-full"
          >
            <SelectValue>
              {val === "true"
                ? "True"
                : val === "false"
                  ? "False"
                  : "Select..."}
            </SelectValue>
          </SelectTrigger>
          <SelectContent dir={dir}>
            <SelectGroup>
              <SelectItem value="true">True</SelectItem>
              <SelectItem value="false">False</SelectItem>
            </SelectGroup>
          </SelectContent>
        </Select>
      );
    }

    case "select":
    case "multiSelect": {
      const listboxId = `${inputId}-listbox`;
      const multiple =
        filter.operator === "inArray" || filter.operator === "notInArray";
      const options = getColumnSelectOptions(columnMeta);
      const selectedValue = multiple
        ? Array.isArray(filter.value)
          ? filter.value
          : filter.value
            ? [filter.value]
            : []
        : Array.isArray(filter.value)
          ? (filter.value[0] ?? undefined)
          : filter.value || undefined;

      return (
        <Faceted
          open={open}
          onOpenChange={onOpenChange}
          value={selectedValue}
          onValueChange={(value) =>
            onFilterUpdate(filter.filterId, {
              value: value ?? (multiple ? [] : ""),
            })
          }
          items={options}
          multiple={multiple}
        >
          <FacetedTrigger
            render={
              <Button
                id={inputId}
                aria-controls={listboxId}
                aria-label={`${columnMeta?.label ?? column.id} filter value${multiple ? "s" : ""}`}
                variant="outline"
                size="sm"
                className="w-full font-normal"
              />
            }
          >
            <FacetedValue
              placeholder={
                columnMeta?.placeholder ??
                `Select option${multiple ? "s" : ""}...`
              }
            />
          </FacetedTrigger>
          <FacetedContent dir={dir} id={listboxId} className="w-52">
            <FacetedInput
              aria-label={`Search ${columnMeta?.label ?? column.id} options`}
              placeholder={columnMeta?.placeholder ?? "Search options..."}
            />
            <FacetedList>
              <FacetedEmpty>No options found.</FacetedEmpty>
              <FacetedGroup>
                {options.map((option) => (
                  <FacetedItem key={option.value} value={option.value}>
                    {option.icon && <option.icon />}
                    <bdi className="flex-1 truncate">{option.label}</bdi>
                    <FacetedItemIndicator>
                      {option.count}
                    </FacetedItemIndicator>
                  </FacetedItem>
                ))}
              </FacetedGroup>
            </FacetedList>
          </FacetedContent>
        </Faceted>
      );
    }

    case "date":
    case "dateRange": {
      const listboxId = `${inputId}-listbox`;
      const label = columnMeta?.label ?? column.id;
      const [rawStart, rawEnd] = Array.isArray(filter.value)
        ? filter.value
        : [filter.value, ""];
      const startDate = fromUtcDayTimestamp(rawStart);
      const endDate = fromUtcDayTimestamp(rawEnd);

      const displayLabel =
        filter.operator === "isBetween"
          ? startDate && endDate
            ? `${formatUtcDate(startDate)} - ${formatUtcDate(endDate)}`
            : startDate
              ? formatUtcDate(startDate)
              : "Pick a date"
          : startDate
            ? formatUtcDate(startDate)
            : "Pick a date";

      return (
        <Popover open={open} onOpenChange={onOpenChange}>
          <PopoverTrigger
            render={
              <Button
                id={inputId}
                aria-controls={listboxId}
                aria-label={`${label} date filter`}
                variant="outline"
                size="sm"
                className={cn(
                  "w-full justify-start text-start font-normal",
                  !startDate && "text-text-muted",
                )}
              />
            }
          >
            <CalendarIcon className="size-3.5" />
            <bdi className="truncate">{displayLabel}</bdi>
          </PopoverTrigger>
          <PopoverContent
            dir={dir}
            id={listboxId}
            align="start"
            className="w-auto p-0"
          >
            {filter.operator === "isBetween" ? (
              <Calendar
                aria-label={`Select ${label} date range`}
                autoFocus
                captionLayout="dropdown"
                timeZone="UTC"
                mode="range"
                selected={
                  startDate ? { from: startDate, to: endDate } : undefined
                }
                onSelect={(range) =>
                  onFilterUpdate(filter.filterId, {
                    value: range
                      ? [
                          toUtcDayTimestamp(range.from),
                          toUtcDayTimestamp(range.to),
                        ]
                      : ["", ""],
                  })
                }
              />
            ) : (
              <Calendar
                aria-label={`Select ${label} date`}
                autoFocus
                captionLayout="dropdown"
                timeZone="UTC"
                mode="single"
                selected={startDate}
                onSelect={(date) => {
                  onFilterUpdate(filter.filterId, {
                    value: toUtcDayTimestamp(date),
                  });
                  onOpenChange(false);
                }}
              />
            )}
          </PopoverContent>
        </Popover>
      );
    }

    default:
      return null;
  }
}
