import {
  CheckCircleIcon,
  DownloadSimpleIcon,
  TrashIcon,
  XIcon,
} from "@phosphor-icons/react";
import {
  type ReactTable,
  type RowData,
  Subscribe,
} from "@tanstack/react-table";
import * as React from "react";
import {
  ActionBar,
  ActionBarClose,
  ActionBarGroup,
  ActionBarSelection,
  ActionBarSeparator,
  ActionBarTooltipItem,
} from "../primitives/action-bar";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "../primitives/dropdown-menu";
import { exportSelectedRowsToCSV } from "./lib/export";
import type { DataTableFeatures } from "./lib/features";
import type {
  BulkActionContext,
  BulkActionItem,
  ConfirmationConfig,
  DataTableActionResult,
} from "./lib/types";
import { getVisibleSelectedRows } from "./lib/utils";

export interface DataTableBulkActionBarProps<TData extends RowData> {
  table: ReactTable<DataTableFeatures, TData, unknown>;
  actions?: BulkActionItem<TData>[];
  getRowId?: (row: TData, index: number) => string | number;
  onExecuteAction?: (result: DataTableActionResult) => void | Promise<void>;
  onRequestConfirm?: (
    config: ConfirmationConfig,
    execute: () => Promise<void>,
  ) => void;
}

export function DataTableBulkActionBar<TData extends RowData>({
  table,
  actions = [],
  getRowId,
  onExecuteAction,
  onRequestConfirm,
}: DataTableBulkActionBarProps<TData>) {
  if (actions.length === 0) return null;

  return (
    <Subscribe source={table.atoms.rowSelection}>
      {() => (
        <DataTableBulkActionBarContent
          table={table}
          actions={actions}
          getRowId={getRowId}
          onExecuteAction={onExecuteAction}
          onRequestConfirm={onRequestConfirm}
        />
      )}
    </Subscribe>
  );
}

function DataTableBulkActionBarContent<TData extends RowData>({
  table,
  actions = [],
  getRowId = (row: TData, index: number) => {
    const record = row as Record<string, unknown>;
    return typeof record?.id === "string" || typeof record?.id === "number"
      ? record.id
      : index;
  },
  onExecuteAction,
  onRequestConfirm,
}: DataTableBulkActionBarProps<TData>) {
  const visibleSelectedRows = getVisibleSelectedRows(table);
  const selectedRowIds = visibleSelectedRows.map((row) => row.id);
  const count = selectedRowIds.length;

  const deselectRows = React.useCallback(
    (rowIds: string[]) => {
      table.setRowSelection((prev) => {
        const next = { ...prev };
        for (const rowId of rowIds) delete next[rowId];
        return next;
      });
    },
    [table],
  );

  const onOpenChange = React.useCallback(
    (open: boolean) => {
      if (!open) deselectRows(selectedRowIds);
    },
    [deselectRows, selectedRowIds],
  );

  const clearSelection = React.useCallback(() => {
    table.resetRowSelection();
  }, [table]);

  const context: BulkActionContext<TData> = React.useMemo(() => {
    const rows = visibleSelectedRows.map((r) => r.original);
    const ids = visibleSelectedRows.map((r, i) => getRowId(r.original, i));
    return {
      rows,
      ids,
      count,
      clearSelection,
      exportSelectedCSV: (opts) => exportSelectedRowsToCSV(table, opts),
    };
  }, [visibleSelectedRows, count, clearSelection, table, getRowId]);

  return (
    <ActionBar open={count > 0} onOpenChange={onOpenChange}>
      <ActionBarSelection>
        <span>{count} selected</span>
        <ActionBarSeparator />
        <ActionBarClose aria-label="Clear selection">
          <XIcon />
        </ActionBarClose>
      </ActionBarSelection>
      <ActionBarSeparator />
      <ActionBarGroup>
        {actions.map((action, index) => (
          <BulkActionItemRenderer
            key={index}
            action={action}
            context={context}
            onExecuteAction={onExecuteAction}
            onRequestConfirm={onRequestConfirm}
          />
        ))}
      </ActionBarGroup>
    </ActionBar>
  );
}

function BulkActionItemRenderer<TData extends RowData>({
  action,
  context,
  onExecuteAction,
  onRequestConfirm,
}: {
  action: BulkActionItem<TData>;
  context: BulkActionContext<TData>;
  onExecuteAction?: (result: DataTableActionResult) => void | Promise<void>;
  onRequestConfirm?: (
    config: ConfirmationConfig,
    execute: () => Promise<void>,
  ) => void;
}) {
  if (action.preset === "export-csv") {
    const Icon = action.icon ?? DownloadSimpleIcon;
    const label = action.label ?? "Export selected CSV";

    return (
      <ActionBarTooltipItem
        label={action.tooltip ?? label}
        icon={<Icon />}
        onClick={(e) => {
          e.preventDefault();
          context.exportSelectedCSV({ filename: action.filename });
        }}
      />
    );
  }

  if (action.options && action.options.length > 0) {
    const Icon = action.icon ?? CheckCircleIcon;
    const label = action.label ?? "Options";

    return (
      <DropdownMenu>
        <DropdownMenuTrigger
          render={
            <ActionBarTooltipItem
              label={action.tooltip ?? label}
              icon={<Icon />}
              disabled={action.disabled}
            />
          }
        />
        <DropdownMenuContent side="top" align="center" className="w-40">
          {action.options.map((opt) => (
            <DropdownMenuItem
              key={String(opt.value)}
              onClick={() => {
                const res = action.onSelectOption?.(opt.value, context);
                if (res && onExecuteAction) void onExecuteAction(res);
              }}
            >
              {opt.icon && <opt.icon className="size-3.5 text-text-muted" />}
              <span>{opt.label}</span>
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    );
  }

  const Icon = action.icon ?? TrashIcon;
  const label = action.label ?? "Action";

  const handleClick = (e: React.MouseEvent) => {
    e.preventDefault();
    if (action.disabled) return;

    if (action.confirm) {
      const cfg =
        typeof action.confirm === "function"
          ? action.confirm(context)
          : action.confirm;
      if (onRequestConfirm) {
        onRequestConfirm(cfg, async () => {
          const res = action.onSelect?.(context);
          if (res && onExecuteAction) await onExecuteAction(res);
        });
        return;
      }
    }

    const res = action.onSelect?.(context);
    if (res && onExecuteAction) void onExecuteAction(res);
  };

  return (
    <ActionBarTooltipItem
      variant={action.variant ?? "secondary"}
      label={action.tooltip ?? label}
      icon={<Icon />}
      disabled={action.disabled}
      onClick={handleClick}
    />
  );
}
