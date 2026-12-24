import { GearIcon } from "@phosphor-icons/react";
import {
  type ReactTable,
  type RowData,
  Subscribe,
} from "@tanstack/react-table";
import * as React from "react";
import { cn } from "../lib/cn";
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
import type { DataTableFeatures } from "./lib/features";

interface DataTableViewOptionsProps<TData extends RowData> extends React.ComponentProps<
  typeof FacetedContent
> {
  table: ReactTable<DataTableFeatures, TData, unknown>;
  disabled?: boolean;
}

export function DataTableViewOptions<TData extends RowData>({
  table,
  disabled,
  className,
  ...props
}: DataTableViewOptionsProps<TData>) {
  const dir = useDirection();
  const columns = React.useMemo(
    () =>
      table
        .getAllLeafColumns()
        .filter(
          (column) => column.accessorFn !== undefined && column.getCanHide(),
        ),
    [table],
  );

  return (
    <Subscribe source={table.atoms.columnVisibility}>
      {(columnVisibility) => (
        <Faceted
          multiple
          value={columns
            .filter((column) => columnVisibility?.[column.id] !== false)
            .map((column) => column.id)}
        >
          <FacetedTrigger
            render={
              <Button
                aria-label="View columns"
                variant="outline"
                size="sm"
                className="ms-auto font-normal"
                disabled={disabled}
              />
            }
          >
            <GearIcon className="size-3.5 text-text-muted" />
            View
          </FacetedTrigger>
          <FacetedContent
            aria-label="Columns"
            dir={dir}
            align="end"
            className={cn("w-44", className)}
            {...props}
          >
            <FacetedInput placeholder="Search columns..." />
            <FacetedList>
              <FacetedEmpty>No columns found.</FacetedEmpty>
              <FacetedGroup>
                {columns.map((column) => (
                  <FacetedItem
                    key={column.id}
                    value={column.id}
                    onSelect={() => column.toggleVisibility()}
                  >
                    <bdi className="truncate">
                      {column.columnDef.meta?.label ?? column.id}
                    </bdi>
                    <FacetedItemIndicator />
                  </FacetedItem>
                ))}
              </FacetedGroup>
            </FacetedList>
          </FacetedContent>
        </Faceted>
      )}
    </Subscribe>
  );
}
