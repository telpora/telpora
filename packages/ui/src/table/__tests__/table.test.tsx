import { fireEvent, render, screen } from "@testing-library/react";
import * as React from "react";
import { describe, expect, it } from "vitest";
import { createColumnBuilder } from "../columns";
import { DataTable } from "../data-table";
import { getDataTableSelectColumn } from "../data-table-select-column";
import { DataTableToolbar } from "../data-table-toolbar";
import { createMemoryAdapter } from "../lib/adapters";
import { buildSelectedRowsCSV, sanitizeCsvCell } from "../lib/export";
import { matchesColumnFilter } from "../lib/filters";
import {
  joinListValue,
  parseColumnFilter,
  parseListValue,
  parseSorting,
  serializeColumnFilter,
  serializeSorting,
} from "../lib/parsers";
import type { ColumnFilterItem } from "../lib/types";
import {
  formatUtcDate,
  fromUtcDayTimestamp,
  getUtcDayBounds,
  toUtcDayTimestamp,
} from "../lib/utils";
import { useDataTable } from "../use-data-table";

interface SampleRow {
  id: string;
  host: string;
  status: string;
  requests: number;
  active: boolean;
  created_at: string;
}

const SAMPLE_ROWS: SampleRow[] = [
  {
    id: "1",
    host: "api.acme.dev",
    status: "active",
    requests: 120,
    active: true,
    created_at: "2026-04-15T00:00:00Z",
  },
  {
    id: "2",
    host: "staging.acme.dev",
    status: "closed",
    requests: 45,
    active: false,
    created_at: "2026-04-14T23:59:59Z",
  },
  {
    id: "3",
    host: "docs.beta.io",
    status: "draining",
    requests: 300,
    active: true,
    created_at: "2026-04-15T23:59:59Z",
  },
  {
    id: "4",
    host: "=SUM(A1)",
    status: "active",
    requests: 10,
    active: true,
    created_at: "2026-04-16T00:00:00Z",
  },
];

describe("URL parsers & wire grammar", () => {
  it("round-trips implicit plain operators and explicit operators", () => {
    const plainText = parseColumnFilter("host", "text", "acme");
    expect(plainText?.operator).toBe("iLike");
    expect(plainText?.value).toBe("acme");
    expect(serializeColumnFilter(plainText!)).toBe("acme");

    const explicitNeg = parseColumnFilter("host", "text", "not.ilike.staging");
    expect(explicitNeg?.operator).toBe("notILike");
    expect(explicitNeg?.value).toBe("staging");
    expect(serializeColumnFilter(explicitNeg!)).toBe("not.ilike.staging");

    const multiSelect = parseColumnFilter(
      "status",
      "multiSelect",
      "active,draining",
    );
    expect(multiSelect?.operator).toBe("inArray");
    expect(multiSelect?.value).toEqual(["active", "draining"]);
    expect(serializeColumnFilter(multiSelect!)).toBe("active,draining");

    const notIn = parseColumnFilter(
      "status",
      "multiSelect",
      "not.in.closed,draining",
    );
    expect(notIn?.operator).toBe("notInArray");
    expect(notIn?.value).toEqual(["closed", "draining"]);
    expect(serializeColumnFilter(notIn!)).toBe("not.in.closed,draining");

    const isEmpty = parseColumnFilter("host", "text", "is.null");
    expect(isEmpty?.operator).toBe("isEmpty");
    expect(serializeColumnFilter(isEmpty!)).toBe("is.null");

    const isNotEmpty = parseColumnFilter("host", "text", "not.is.null");
    expect(isNotEmpty?.operator).toBe("isNotEmpty");
    expect(serializeColumnFilter(isNotEmpty!)).toBe("not.is.null");

    const between = parseColumnFilter("requests", "range", "10,200");
    expect(between?.operator).toBe("isBetween");
    expect(between?.value).toEqual(["10", "200"]);
    expect(serializeColumnFilter(between!)).toBe("10,200");
  });

  it("handles RFC-4180 CSV quoting in list values", () => {
    const joined = joinListValue(["a,b", 'say "hi"', "plain"]);
    expect(joined).toBe('"a,b","say ""hi""",plain');
    expect(parseListValue(joined, "inArray")).toEqual([
      "a,b",
      'say "hi"',
      "plain",
    ]);
  });

  it("round-trips multi-column sorting", () => {
    const parsed = parseSorting("created_at.desc,host.asc", [
      "created_at",
      "host",
    ]);
    expect(parsed).toEqual([
      { id: "created_at", desc: true },
      { id: "host", desc: false },
    ]);
    expect(serializeSorting(parsed!)).toBe("created_at.desc,host.asc");
    expect(parseSorting("unknown.asc", ["host"])).toBeNull();
  });
});

describe("Strict UTC date handling", () => {
  it("keeps UTC calendar day boundaries exact with zero timezone drift", () => {
    const ts = toUtcDayTimestamp(new Date("2026-04-15T18:45:00Z"));
    expect(ts).toBe(String(Date.UTC(2026, 3, 15, 0, 0, 0, 0)));
    expect(formatUtcDate(ts)).toBe("Apr 15, 2026");

    const parsed = fromUtcDayTimestamp("2026-04-15");
    expect(parsed?.toISOString()).toBe("2026-04-15T00:00:00.000Z");

    const bounds = getUtcDayBounds("2026-04-15");
    expect(bounds).toEqual([
      Date.UTC(2026, 3, 15, 0, 0, 0, 0),
      Date.UTC(2026, 3, 15, 23, 59, 59, 999),
    ]);

    const eqRule: ColumnFilterItem = {
      id: "created_at",
      value: ts,
      variant: "date",
      operator: "eq",
      filterId: "d1",
    };
    expect(matchesColumnFilter("2026-04-15T00:00:00Z", eqRule)).toBe(true);
    expect(matchesColumnFilter("2026-04-15T23:59:59Z", eqRule)).toBe(true);
    expect(matchesColumnFilter("2026-04-14T23:59:59Z", eqRule)).toBe(false);
    expect(matchesColumnFilter("2026-04-16T00:00:00Z", eqRule)).toBe(false);
  });
});

describe("Selected-rows CSV export & formula neutralization", () => {
  it("neutralizes spreadsheet formula prefixes", () => {
    expect(sanitizeCsvCell("=SUM(A1)")).toBe("'=SUM(A1)");
    expect(sanitizeCsvCell("+cmd")).toBe("'+cmd");
    expect(sanitizeCsvCell("-1+1")).toBe("'-1+1");
    expect(sanitizeCsvCell("@mention")).toBe("'@mention");
    expect(sanitizeCsvCell('a, "b"')).toBe('"a, ""b"""');
  });

  it("exports ONLY selected rows and returns null when none selected", () => {
    let csvResult: string | null = null;

    function Harness({ selectRow }: { selectRow: boolean }) {
      const col = createColumnBuilder<SampleRow>();
      const { table } = useDataTable<SampleRow>({
        mode: "client",
        data: SAMPLE_ROWS,
        adapter: createMemoryAdapter(),
        getRowId: (r) => r.id,
        initialState: {
          rowSelection: selectRow ? { "1": true, "4": true } : {},
        },
        columns: [
          getDataTableSelectColumn<SampleRow>(),
          col.text("host", { header: "Host" }),
          col.text("status", { header: "Status" }),
        ],
      });
      csvResult = buildSelectedRowsCSV(table);
      return <DataTable table={table} />;
    }

    const { unmount } = render(<Harness selectRow={false} />);
    expect(csvResult).toBeNull();
    unmount();

    render(<Harness selectRow={true} />);
    expect(csvResult).toBe("Host,Status\r\napi.acme.dev,active\r\n'=SUM(A1),active");
  });
});

describe("Unified toolbar (basic + advanced on one state)", () => {
  it("synchronizes inline quick filter and Filter menu count on the same state", () => {
    function TestTable() {
      const [adapter] = React.useState(() => createMemoryAdapter());
      const col = createColumnBuilder<SampleRow>();
      const { table } = useDataTable<SampleRow>({
        mode: "client",
        data: SAMPLE_ROWS,
        adapter,
        getRowId: (r) => r.id,
        columns: [
          col.text("host", {
            header: "Host",
            enableColumnFilter: true,
            meta: { variant: "text", placeholder: "Filter host..." },
          }),
          col.text("status", {
            header: "Status",
            enableColumnFilter: true,
            meta: {
              variant: "multiSelect",
              options: [
                { label: "Active", value: "active" },
                { label: "Closed", value: "closed" },
                { label: "Draining", value: "draining" },
              ],
            },
          }),
        ],
      });

      return (
        <DataTable table={table}>
          <DataTableToolbar table={table} />
        </DataTable>
      );
    }

    render(<TestTable />);
    expect(screen.getByText("api.acme.dev")).toBeTruthy();
    expect(screen.getByText("docs.beta.io")).toBeTruthy();

    // Typing in the inline quick filter updates the unified columnFilters state
    const hostInput = screen.getByPlaceholderText("Filter host...");
    fireEvent.change(hostInput, { target: { value: "acme" } });

    expect(screen.getByText("api.acme.dev")).toBeTruthy();
    expect(screen.getByText("staging.acme.dev")).toBeTruthy();
    expect(screen.queryByText("docs.beta.io")).toBeNull();

    // Reset button appears and clears filters
    const resetBtn = screen.getByRole("button", { name: "Reset filters" });
    fireEvent.click(resetBtn);
    expect(screen.getByText("docs.beta.io")).toBeTruthy();
  });
});
