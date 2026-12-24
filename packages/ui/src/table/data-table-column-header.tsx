import {
  CaretDownIcon,
  CaretUpDownIcon,
  CaretUpIcon,
  EyeSlashIcon,
  XIcon,
} from "@phosphor-icons/react";
import { type Column, type RowData, Subscribe } from "@tanstack/react-table";
import type * as React from "react";
import { cn } from "../lib/cn";
import { Button } from "../primitives/button";
import { useDirection } from "../primitives/direction";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "../primitives/dropdown-menu";
import type { DataTableFeatures } from "./lib/features";

interface DataTableColumnHeaderProps<
  TData extends RowData,
  TValue,
> extends React.ComponentProps<typeof DropdownMenuTrigger> {
  column: Column<DataTableFeatures, TData, TValue>;
  label?: string;
}

export function DataTableColumnHeader<TData extends RowData, TValue>({
  column,
  label: labelProp,
  className,
  ...props
}: DataTableColumnHeaderProps<TData, TValue>) {
  const dir = useDirection();
  const label = labelProp ?? column.columnDef.meta?.label ?? column.id;
  const canSort = column.getCanSort();
  const canHide = column.getCanHide();

  if (!canSort && !canHide) {
    return <div className={cn(className)}>{label}</div>;
  }

  return (
    <Subscribe
      source={column.table.atoms.sorting}
      selector={(sorting) => {
        const entry = sorting.find((item) => item.id === column.id);
        return entry ? (entry.desc ? "desc" : "asc") : false;
      }}
    >
      {(isSorted) => (
        <DropdownMenu>
          <DropdownMenuTrigger
            render={
              <Button
                variant="ghost"
                size="sm"
                className={cn(
                  "-ms-1.5 flex h-8 items-center gap-1.5 px-2 py-1 text-xs font-medium text-text-muted hover:text-foreground data-popup-open:bg-surface-hover [&_svg]:size-3.5 [&_svg]:shrink-0",
                  className,
                )}
              />
            }
            {...props}
          >
            <span>{label}</span>
            {canSort &&
              (isSorted === "desc" ? (
                <CaretDownIcon />
              ) : isSorted === "asc" ? (
                <CaretUpIcon />
              ) : (
                <CaretUpDownIcon />
              ))}
          </DropdownMenuTrigger>
          <DropdownMenuContent dir={dir} align="start" className="w-32">
            {canSort && (
              <>
                <DropdownMenuCheckboxItem
                  checked={isSorted === "asc"}
                  onClick={() => column.toggleSorting(false)}
                >
                  <CaretUpIcon className="text-text-muted" />
                  Asc
                </DropdownMenuCheckboxItem>
                <DropdownMenuCheckboxItem
                  checked={isSorted === "desc"}
                  onClick={() => column.toggleSorting(true)}
                >
                  <CaretDownIcon className="text-text-muted" />
                  Desc
                </DropdownMenuCheckboxItem>
                {isSorted && (
                  <DropdownMenuItem onClick={() => column.clearSorting()}>
                    <XIcon className="text-text-muted" />
                    Reset
                  </DropdownMenuItem>
                )}
              </>
            )}
            {canHide && (
              <DropdownMenuCheckboxItem
                checked={!column.getIsVisible()}
                onClick={() => column.toggleVisibility(false)}
              >
                <EyeSlashIcon className="text-text-muted" />
                Hide
              </DropdownMenuCheckboxItem>
            )}
          </DropdownMenuContent>
        </DropdownMenu>
      )}
    </Subscribe>
  );
}
