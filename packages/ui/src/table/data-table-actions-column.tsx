import { DotsThreeIcon } from "@phosphor-icons/react";
import type {
  CellContext,
  ColumnDef,
  Row,
  RowData,
} from "@tanstack/react-table";
import type * as React from "react";
import { Button } from "../primitives/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "../primitives/dropdown-menu";
import type { DataTableFeatures } from "./lib/features";
import type {
  ConfirmationConfig,
  DataTableActionResult,
  RowActionItem,
} from "./lib/types";

interface GetDataTableActionsColumnOptions<TData extends RowData> extends Omit<
  Partial<ColumnDef<DataTableFeatures, TData>>,
  "id" | "header" | "cell"
> {
  actions:
    | ((context: CellContext<DataTableFeatures, TData>) => React.ReactNode)
    | ((row: TData) => RowActionItem<TData>[]);
  declarative?: boolean;
  onExecuteAction?: (result: DataTableActionResult) => void | Promise<void>;
  onRequestConfirm?: (
    config: ConfirmationConfig,
    execute: () => Promise<void>,
  ) => void;
  getAriaLabel?: (row: Row<DataTableFeatures, TData>) => string;
}

export function getDataTableActionsColumn<TData extends RowData>({
  actions,
  declarative = false,
  onExecuteAction,
  onRequestConfirm,
  getAriaLabel = (row) => `Open actions for row ${row.index + 1}`,
  size = 48,
  enableHiding = false,
  enableSorting = false,
  ...props
}: GetDataTableActionsColumnOptions<TData>): ColumnDef<
  DataTableFeatures,
  TData
> {
  return {
    id: "actions",
    header: () => <span className="sr-only">Actions</span>,
    cell: (context) => {
      if (declarative) {
        const items = (actions as (row: TData) => RowActionItem<TData>[])(
          context.row.original,
        ).filter((item) => !("hidden" in item && item.hidden));

        if (items.length === 0) return null;

        return (
          <div onClick={(e) => e.stopPropagation()}>
            <DropdownMenu>
              <DropdownMenuTrigger
                render={
                  <Button
                    aria-label={getAriaLabel(context.row)}
                    variant="ghost"
                    size="icon-sm"
                    className="text-text-muted data-popup-open:bg-surface-hover"
                  />
                }
              >
                <DotsThreeIcon />
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" className="w-44">
                {renderRowActionItems(
                  items,
                  context.row.original,
                  onExecuteAction,
                  onRequestConfirm,
                )}
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        );
      }

      return (
        <div onClick={(e) => e.stopPropagation()}>
          <DropdownMenu>
            <DropdownMenuTrigger
              render={
                <Button
                  aria-label={getAriaLabel(context.row)}
                  variant="ghost"
                  size="icon-sm"
                  className="text-text-muted data-popup-open:bg-surface-hover"
                />
              }
            >
              <DotsThreeIcon />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {(
                actions as (
                  ctx: CellContext<DataTableFeatures, TData>,
                ) => React.ReactNode
              )(context)}
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      );
    },
    size,
    enableHiding,
    enableSorting,
    ...props,
  };
}

function renderRowActionItems<TData extends RowData>(
  items: RowActionItem<TData>[],
  row: TData,
  onExecuteAction?: (result: DataTableActionResult) => void | Promise<void>,
  onRequestConfirm?: (
    config: ConfirmationConfig,
    execute: () => Promise<void>,
  ) => void,
): React.ReactNode {
  return items.map((item, idx) => {
    if ("separator" in item && item.separator === true) {
      return <DropdownMenuSeparator key={`sep-${idx}`} />;
    }
    if ("groupLabel" in item && typeof item.groupLabel === "string") {
      return (
        <DropdownMenuLabel key={`grp-${idx}`}>
          {item.groupLabel}
        </DropdownMenuLabel>
      );
    }

    const action = item as import("./lib/types").ActionRowItem<TData>;
    if (action.hidden) return null;
    const Icon = action.icon;

    if (action.options && action.options.length > 0) {
      return (
        <DropdownMenuSub key={`sub-${idx}`}>
          <DropdownMenuSubTrigger disabled={action.disabled}>
            {Icon && <Icon className="size-3.5 text-text-muted" />}
            <span>{action.label}</span>
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent>
            <DropdownMenuRadioGroup
              value={action.value !== undefined ? String(action.value) : ""}
              onValueChange={(val) => {
                const res = action.onValueChange?.(val, row);
                if (res && onExecuteAction) void onExecuteAction(res);
              }}
            >
              {action.options.map((opt) => (
                <DropdownMenuRadioItem
                  key={String(opt.value)}
                  value={String(opt.value)}
                >
                  {opt.icon && <opt.icon className="size-3.5 text-text-muted" />}
                  <span>{opt.label}</span>
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      );
    }

    if (action.children && action.children.length > 0) {
      return (
        <DropdownMenuSub key={`nested-${idx}`}>
          <DropdownMenuSubTrigger disabled={action.disabled}>
            {Icon && <Icon className="size-3.5 text-text-muted" />}
            <span>{action.label}</span>
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent>
            <DropdownMenuGroup>
              {renderRowActionItems(
                action.children,
                row,
                onExecuteAction,
                onRequestConfirm,
              )}
            </DropdownMenuGroup>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      );
    }

    const runAction = () => {
      if (action.href) {
        window.location.assign(action.href);
        return;
      }
      const res = action.onSelect?.(row);
      if (res && onExecuteAction) void onExecuteAction(res);
    };

    return (
      <DropdownMenuItem
        key={`act-${idx}`}
        variant={action.variant}
        disabled={action.disabled}
        onClick={() => {
          if (action.confirm) {
            const cfg =
              typeof action.confirm === "function"
                ? action.confirm(row)
                : action.confirm;
            if (onRequestConfirm) {
              onRequestConfirm(cfg, async () => {
                const res = action.onSelect?.(row);
                if (res && onExecuteAction) await onExecuteAction(res);
              });
              return;
            }
          }
          runAction();
        }}
      >
        {Icon && <Icon className="size-3.5" />}
        <span>{action.label}</span>
        {action.shortcut && (
          <DropdownMenuShortcut>{action.shortcut}</DropdownMenuShortcut>
        )}
      </DropdownMenuItem>
    );
  });
}
