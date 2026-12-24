import {
  ArrowsVerticalIcon,
  CaretUpDownIcon,
  DotsSixVerticalIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import {
  type ColumnSort,
  type ReactTable,
  type RowData,
  Subscribe,
} from "@tanstack/react-table";
import * as React from "react";
import { cn } from "../lib/cn";
import { Badge } from "../primitives/badge";
import { Button } from "../primitives/button";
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
} from "../primitives/faceted";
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
import type { DataTableFeatures } from "./lib/features";

const SORT_SHORTCUT_KEY = "s";
const REMOVE_SORT_SHORTCUTS = new Set(["backspace", "delete"]);

const SORT_DIRECTIONS = [
  { label: "Asc", value: "asc" },
  { label: "Desc", value: "desc" },
] as const;

interface DataTableSortMenuProps<TData extends RowData> extends React.ComponentProps<
  typeof PopoverContent
> {
  table: ReactTable<DataTableFeatures, TData, unknown>;
  disabled?: boolean;
  columnLabels?: Record<string, string>;
}

export function DataTableSortMenu<TData extends RowData>({
  table,
  disabled,
  ...props
}: DataTableSortMenuProps<TData>) {
  return (
    <Subscribe source={table.atoms.sorting}>
      {(sorting) => (
        <DataTableSortMenuContent
          table={table}
          sorting={sorting}
          disabled={disabled}
          {...props}
        />
      )}
    </Subscribe>
  );
}

interface DataTableSortMenuContentProps<TData extends RowData> extends DataTableSortMenuProps<TData> {
  sorting: ColumnSort[];
}

function formatColumnIdLabel(id: string): string {
  return id
    .replace(/[._-]+/g, " ")
    .replace(/\b\w/g, (ch) => ch.toUpperCase());
}

function DataTableSortMenuContent<TData extends RowData>({
  table,
  sorting,
  disabled,
  columnLabels: columnLabelsProp,
  ...props
}: DataTableSortMenuContentProps<TData>) {
  const dir = useDirection();
  const id = React.useId();
  const labelId = React.useId();
  const descriptionId = React.useId();
  const [open, setOpen] = React.useState(false);
  const addButtonRef = React.useRef<HTMLButtonElement>(null);

  const { columnLabels, columns } = React.useMemo(() => {
    const labels = new Map<string, string>();
    if (columnLabelsProp) {
      for (const [colId, colLabel] of Object.entries(columnLabelsProp)) {
        if (colLabel) labels.set(colId, colLabel);
      }
    }
    const sortingIds = new Set(sorting.map((s) => s.id));
    const availableColumns: { id: string; label: string }[] = [];

    for (const column of table.getAllColumns()) {
      if (!column.getCanSort()) continue;
      const label =
        column.columnDef.meta?.label ??
        labels.get(column.id) ??
        formatColumnIdLabel(column.id);
      labels.set(column.id, label);
      if (!sortingIds.has(column.id)) {
        availableColumns.push({ id: column.id, label });
      }
    }

    return { columnLabels: labels, columns: availableColumns };
  }, [sorting, table, columnLabelsProp]);

  const onSortAdd = React.useCallback(() => {
    const first = columns[0];
    if (!first) return;
    table.setSorting((prev) => [...prev, { id: first.id, desc: false }]);
  }, [columns, table]);

  const onSortUpdate = React.useCallback(
    (sortId: string, updates: Partial<ColumnSort>) => {
      table.setSorting((prev) =>
        prev.map((sort) =>
          sort.id === sortId ? { ...sort, ...updates } : sort,
        ),
      );
    },
    [table],
  );

  const onSortRemove = React.useCallback(
    (sortId: string) => {
      table.setSorting((prev) => prev.filter((sort) => sort.id !== sortId));
    },
    [table],
  );

  const onSortingReset = React.useCallback(() => {
    table.setSorting(table.initialState.sorting ?? []);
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
        event.key.toLowerCase() === SORT_SHORTCUT_KEY &&
        (event.ctrlKey || event.metaKey || (!event.altKey && !event.ctrlKey && !event.metaKey))
      ) {
        if (event.metaKey || event.ctrlKey) return;
        event.preventDefault();
        if (event.shiftKey) {
          onSortingReset();
        } else {
          setOpen((prev) => !prev);
        }
      }
    }

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onSortingReset]);

  const onTriggerKeyDown = React.useCallback(
    (event: React.KeyboardEvent<HTMLButtonElement>) => {
      if (
        REMOVE_SORT_SHORTCUTS.has(event.key.toLowerCase()) &&
        sorting.length > 0
      ) {
        event.preventDefault();
        onSortingReset();
      }
    },
    [sorting.length, onSortingReset],
  );

  return (
    <Sortable
      value={sorting}
      onValueChange={(next) => table.setSorting(next)}
      getItemValue={(item) => item.id}
      getItemLabel={(item) => columnLabels.get(item.id) ?? item.id}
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
          <ArrowsVerticalIcon className="size-3.5 text-text-muted" />
          Sort
          {sorting.length > 0 && (
            <Badge
              variant="secondary"
              className="h-[18px] rounded-[4px] px-1 font-mono text-[10.5px] font-normal"
            >
              {sorting.length}
            </Badge>
          )}
        </PopoverTrigger>
        <PopoverContent
          dir={dir}
          aria-labelledby={labelId}
          aria-describedby={descriptionId}
          className="flex w-full max-w-(--available-width) flex-col gap-3.5 p-4 sm:min-w-[380px]"
          {...props}
        >
          <div className="flex flex-col gap-1">
            <h4 id={labelId} className="leading-none font-medium text-text-heading">
              {sorting.length > 0 ? "Sort by" : "No sorting applied"}
            </h4>
            <p
              id={descriptionId}
              className={cn(
                "text-xs text-text-muted",
                sorting.length > 0 && "sr-only",
              )}
            >
              {sorting.length > 0
                ? "Modify sorting to organize your rows."
                : "Add sorting to organize your rows."}
            </p>
          </div>
          {sorting.length > 0 && (
            <SortableContent
              render={
                <ul className="flex max-h-[300px] flex-col gap-2 overflow-y-auto p-1" />
              }
            >
              {sorting.map((sort) => (
                <DataTableSortItem
                  key={sort.id}
                  sort={sort}
                  sortItemId={`${id}-sort-${sort.id}`}
                  columns={columns}
                  columnLabels={columnLabels}
                  onSortUpdate={onSortUpdate}
                  onSortRemove={onSortRemove}
                />
              ))}
            </SortableContent>
          )}
          <div className="flex w-full items-center gap-2">
            <Button
              size="sm"
              ref={addButtonRef}
              onClick={onSortAdd}
              disabled={columns.length === 0}
            >
              Add sort
            </Button>
            {sorting.length > 0 && (
              <Button variant="outline" size="sm" onClick={onSortingReset}>
                Reset sorting
              </Button>
            )}
          </div>
        </PopoverContent>
      </Popover>
      <SortableOverlay>
        <div className="flex items-center gap-2">
          <div className="h-8 w-[180px] rounded-lg bg-primary/10" />
          <div className="h-8 w-24 rounded-lg bg-primary/10" />
          <div className="size-8 shrink-0 rounded-lg bg-primary/10" />
          <div className="size-8 shrink-0 rounded-lg bg-primary/10" />
        </div>
      </SortableOverlay>
    </Sortable>
  );
}

interface DataTableSortItemProps {
  sort: ColumnSort;
  sortItemId: string;
  columns: { id: string; label: string }[];
  columnLabels: Map<string, string>;
  onSortUpdate: (sortId: string, updates: Partial<ColumnSort>) => void;
  onSortRemove: (sortId: string) => void;
}

function DataTableSortItem({
  sort,
  sortItemId,
  columns,
  columnLabels,
  onSortUpdate,
  onSortRemove,
}: DataTableSortItemProps) {
  const dir = useDirection();
  const fieldListboxId = `${sortItemId}-field-listbox`;
  const directionListboxId = `${sortItemId}-direction-listbox`;

  const [showFieldSelector, setShowFieldSelector] = React.useState(false);

  const onItemKeyDown = React.useCallback(
    (event: React.KeyboardEvent<HTMLDivElement>) => {
      if (
        event.target instanceof HTMLInputElement ||
        event.target instanceof HTMLTextAreaElement
      ) {
        return;
      }

      if (showFieldSelector) return;

      if (REMOVE_SORT_SHORTCUTS.has(event.key.toLowerCase())) {
        event.preventDefault();
        onSortRemove(sort.id);
      }
    },
    [sort.id, showFieldSelector, onSortRemove],
  );

  return (
    <SortableItem value={sort.id} render={<li />} onKeyDown={onItemKeyDown}>
      <div className="flex items-center gap-2">
        <Faceted
          open={showFieldSelector}
          onOpenChange={setShowFieldSelector}
          value={sort.id}
          onValueChange={(value) => {
            if (typeof value === "string" && value) {
              onSortUpdate(sort.id, { id: value });
            }
          }}
        >
          <FacetedTrigger
            render={
              <Button
                aria-controls={fieldListboxId}
                variant="outline"
                size="sm"
                className="w-44 justify-between font-normal"
              />
            }
          >
            <span className="truncate">
              {columnLabels.get(sort.id) ?? formatColumnIdLabel(sort.id)}
            </span>
            <CaretUpDownIcon className="size-3.5 opacity-50" />
          </FacetedTrigger>
          <FacetedContent
            dir={dir}
            id={fieldListboxId}
            className="w-48 origin-(--transform-origin)"
          >
            <FacetedInput placeholder="Search fields..." />
            <FacetedList>
              <FacetedEmpty>No fields found.</FacetedEmpty>
              <FacetedGroup>
                {columns.map((column) => (
                  <FacetedItem key={column.id} value={column.id}>
                    <bdi className="truncate">{column.label}</bdi>
                    <FacetedItemIndicator />
                  </FacetedItem>
                ))}
              </FacetedGroup>
            </FacetedList>
          </FacetedContent>
        </Faceted>

        <Select
          value={sort.desc ? "desc" : "asc"}
          onValueChange={(value) => {
            if (!value) return;
            onSortUpdate(sort.id, { desc: value === "desc" });
          }}
        >
          <SelectTrigger
            aria-controls={directionListboxId}
            size="sm"
            className="w-24"
          >
            <SelectValue>{sort.desc ? "Desc" : "Asc"}</SelectValue>
          </SelectTrigger>
          <SelectContent dir={dir} id={directionListboxId} className="min-w-24">
            <SelectGroup>
              {SORT_DIRECTIONS.map((direction) => (
                <SelectItem key={direction.value} value={direction.value}>
                  {direction.label}
                </SelectItem>
              ))}
            </SelectGroup>
          </SelectContent>
        </Select>

        <Button
          aria-label={`Remove ${columnLabels.get(sort.id) ?? sort.id} sort`}
          variant="outline"
          size="icon-sm"
          className="shrink-0"
          onClick={() => onSortRemove(sort.id)}
        >
          <TrashIcon />
        </Button>

        <SortableItemHandle
          render={
            <Button
              aria-label={`Reorder ${columnLabels.get(sort.id) ?? sort.id} sort`}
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
