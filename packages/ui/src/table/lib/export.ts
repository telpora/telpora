import type { RowData, Table } from "@tanstack/react-table";
import type { DataTableFeatures } from "./features";
import { getVisibleSelectedRows } from "./utils";

const FORMULA_PREFIX_REGEX = /^[=+\-@\t\r]/;
const EXCLUDED_COLUMN_IDS = new Set(["select", "actions", "expand"]);

export function sanitizeCsvCell(raw: unknown): string {
  if (raw === null || raw === undefined) return "";
  let text =
    typeof raw === "object"
      ? JSON.stringify(raw)
      : String(raw as string | number | boolean);

  if (FORMULA_PREFIX_REGEX.test(text)) {
    text = `'${text}`;
  }

  if (/[",\r\n]/.test(text)) {
    return `"${text.replace(/"/g, '""')}"`;
  }
  return text;
}

export function buildSelectedRowsCSV<TData extends RowData>(
  table: Table<DataTableFeatures, TData>,
  opts: { excludeColumns?: readonly string[] } = {},
): string | null {
  const selectedRows = getVisibleSelectedRows(table);
  if (selectedRows.length === 0) return null;

  const excluded = new Set([
    ...EXCLUDED_COLUMN_IDS,
    ...(opts.excludeColumns ?? []),
  ]);
  const columns = table
    .getVisibleLeafColumns()
    .filter((column) => !excluded.has(column.id));

  if (columns.length === 0) return null;

  const headerLine = columns
    .map((column) => sanitizeCsvCell(column.columnDef.meta?.label ?? column.id))
    .join(",");

  const dataLines = selectedRows.map((row) =>
    columns
      .map((column) => sanitizeCsvCell(row.getValue(column.id)))
      .join(","),
  );

  return [headerLine, ...dataLines].join("\r\n");
}

/**
 * Exports ONLY the currently selected rows to a client-side CSV download.
 * Full-table server export is intentionally out of scope (D34).
 */
export function exportSelectedRowsToCSV<TData extends RowData>(
  table: Table<DataTableFeatures, TData>,
  opts: { filename?: string; excludeColumns?: readonly string[] } = {},
): boolean {
  const csv = buildSelectedRowsCSV(table, opts);
  if (!csv || typeof window === "undefined") return false;

  const filename = opts.filename
    ? opts.filename.endsWith(".csv")
      ? opts.filename
      : `${opts.filename}.csv`
    : "export-selected.csv";

  const blob = new Blob([csv], { type: "text/csv;charset=utf-8;" });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.style.display = "none";
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
  URL.revokeObjectURL(url);
  return true;
}
