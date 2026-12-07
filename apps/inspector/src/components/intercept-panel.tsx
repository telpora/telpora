import { useState } from "preact/hooks";
import {
  deleteBreakpointRule,
  deleteMockRule,
  resolvePausedRequest,
  upsertBreakpointRule,
  upsertMockRule,
} from "../api";
import { PlusIcon, ShieldIcon, TrashIcon } from "../icons";
import {
  decodeBytes,
  encodeBytes,
  type BreakpointRule,
  type MockRule,
  type PausedRequest,
} from "../types";

interface InterceptPanelProps {
  breakpoints: BreakpointRule[];
  paused: PausedRequest[];
  mocks: MockRule[];
  onRefresh: () => void;
}

function PausedCard({
  item,
  onResolved,
}: {
  item: PausedRequest;
  onResolved: () => void;
}) {
  const [method, setMethod] = useState(item.method);
  const [path, setPath] = useState(item.path);
  const [body, setBody] = useState(() => decodeBytes(item.body));
  const [respondStatus, setRespondStatus] = useState(200);
  const [respondBody, setRespondBody] = useState('{"mocked":true}');
  const [busy, setBusy] = useState(false);

  const act = async (mode: "continue" | "respond" | "abort") => {
    setBusy(true);
    try {
      if (mode === "continue") {
        await resolvePausedRequest(item.id, {
          action: "continue",
          method,
          path,
          headers: item.headers,
          body: encodeBytes(body),
        });
      } else if (mode === "respond") {
        await resolvePausedRequest(item.id, {
          action: "respond",
          status: respondStatus,
          headers: [["content-type", "application/json"]],
          body: encodeBytes(respondBody),
        });
      } else {
        await resolvePausedRequest(item.id, {
          action: "abort",
          reason: "Aborted by developer in Inspector",
        });
      }
      onResolved();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="space-y-3 rounded-xl border border-amber-500/45 bg-amber-500/8 p-3.5">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="rounded-full bg-amber-500 px-2 py-0.5 text-[10px] font-bold text-black">
            PAUSED
          </span>
          <span class="font-mono text-xs font-semibold text-foreground">{item.rule_name}</span>
          <span class="font-mono text-[11px] text-muted-foreground">{item.scope_key}</span>
        </div>
        <span class="font-mono text-[10px] text-muted-foreground">{item.id}</span>
      </div>

      <div class="grid grid-cols-1 gap-2 sm:grid-cols-[100px_1fr]">
        <input
          value={method}
          onInput={(e) => setMethod((e.target as HTMLInputElement).value)}
          class="rounded-lg border border-border bg-input px-2 py-1 font-mono text-xs text-foreground"
        />
        <input
          value={path}
          onInput={(e) => setPath((e.target as HTMLInputElement).value)}
          class="rounded-lg border border-border bg-input px-2 py-1 font-mono text-xs text-foreground"
        />
      </div>

      <textarea
        rows={3}
        value={body}
        onInput={(e) => setBody((e.target as HTMLTextAreaElement).value)}
        placeholder="Request body (editable before forwarding)"
        class="w-full rounded-lg border border-border bg-input p-2 font-mono text-xs text-foreground"
      />

      <div class="flex flex-wrap items-center justify-between gap-2 border-t border-border/60 pt-2.5">
        <div class="flex items-center gap-2">
          <input
            type="number"
            value={respondStatus}
            onInput={(e) => setRespondStatus(Number((e.target as HTMLInputElement).value) || 200)}
            class="w-20 rounded-md border border-border bg-input px-2 py-1 font-mono text-xs text-foreground"
          />
          <input
            type="text"
            value={respondBody}
            onInput={(e) => setRespondBody((e.target as HTMLInputElement).value)}
            placeholder="Synthetic response body"
            class="w-48 rounded-md border border-border bg-input px-2 py-1 font-mono text-xs text-foreground"
          />
        </div>
        <div class="flex items-center gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={() => void act("abort")}
            class="rounded-lg border border-red-500/40 px-2.5 py-1 text-xs font-medium text-red-600 hover:bg-red-500/10 dark:text-red-400"
          >
            Abort
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void act("respond")}
            class="rounded-lg border border-border bg-card px-2.5 py-1 text-xs font-medium text-foreground hover:bg-accent"
          >
            Respond
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void act("continue")}
            class="rounded-lg bg-primary px-3 py-1 text-xs font-semibold text-primary-foreground hover:opacity-90"
          >
            Continue
          </button>
        </div>
      </div>
    </div>
  );
}

export function InterceptPanel({
  breakpoints,
  paused,
  mocks,
  onRefresh,
}: InterceptPanelProps) {
  const [bpMethod, setBpMethod] = useState("POST");
  const [bpPath, setBpPath] = useState("/webhooks/*");
  const [bpName, setBpName] = useState("");

  const [mockMethod, setMockMethod] = useState("GET");
  const [mockPath, setMockPath] = useState("/api/mock/*");
  const [mockStatus, setMockStatus] = useState(200);
  const [mockDelay, setMockDelay] = useState(0);
  const [mockBody, setMockBody] = useState('{"ok":true}');

  const addBreakpoint = async (e: Event) => {
    e.preventDefault();
    if (!bpPath.trim()) return;
    await upsertBreakpointRule({
      id: "",
      name: bpName.trim(),
      enabled: true,
      method: bpMethod === "ANY" ? null : bpMethod,
      path_pattern: bpPath.trim(),
    });
    setBpName("");
    onRefresh();
  };

  const addMock = async (e: Event) => {
    e.preventDefault();
    if (!mockPath.trim()) return;
    await upsertMockRule({
      id: "",
      name: "",
      enabled: true,
      method: mockMethod === "ANY" ? null : mockMethod,
      path_pattern: mockPath.trim(),
      status: mockStatus,
      headers: [["content-type", "application/json"]],
      body: mockBody,
      delay_ms: mockDelay,
    });
    onRefresh();
  };

  return (
    <div class="grid h-full min-h-0 grid-cols-1 gap-3 overflow-y-auto p-3 lg:grid-cols-2">
      {/* Left column: Paused Queue + Breakpoint Rules */}
      <section class="flex flex-col gap-3 rounded-2xl border border-border bg-card p-4">
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-2">
            <ShieldIcon class="size-4 text-[var(--brand-accent)]" />
            <h2 class="text-sm font-semibold text-foreground">Mid-Flight Breakpoints</h2>
          </div>
          <span class="rounded-full bg-muted px-2 py-0.5 font-mono text-[11px] text-muted-foreground">
            {paused.length} paused · {breakpoints.length} rules
          </span>
        </div>

        {paused.length > 0 && (
          <div class="space-y-2.5">
            {paused.map((item) => (
              <PausedCard key={item.id} item={item} onResolved={onRefresh} />
            ))}
          </div>
        )}

        <form onSubmit={(e) => void addBreakpoint(e)} class="space-y-2 rounded-xl border border-border bg-background/60 p-3">
          <div class="text-xs font-medium text-foreground">New Breakpoint Rule</div>
          <div class="grid grid-cols-1 gap-2 sm:grid-cols-[90px_1fr]">
            <select
              value={bpMethod}
              onChange={(e) => setBpMethod((e.target as HTMLSelectElement).value)}
              class="rounded-lg border border-border bg-input px-2 py-1.5 font-mono text-xs text-foreground"
            >
              {["ANY", "GET", "POST", "PUT", "PATCH", "DELETE"].map((m) => (
                <option key={m} value={m}>
                  {m}
                </option>
              ))}
            </select>
            <input
              type="text"
              value={bpPath}
              onInput={(e) => setBpPath((e.target as HTMLInputElement).value)}
              placeholder="/webhooks/*"
              class="rounded-lg border border-border bg-input px-2.5 py-1.5 font-mono text-xs text-foreground"
            />
          </div>
          <div class="flex items-center gap-2">
            <input
              type="text"
              value={bpName}
              onInput={(e) => setBpName((e.target as HTMLInputElement).value)}
              placeholder="Rule label (optional)"
              class="flex-1 rounded-lg border border-border bg-input px-2.5 py-1.5 text-xs text-foreground"
            />
            <button
              type="submit"
              class="inline-flex items-center gap-1 rounded-lg bg-primary px-3 py-1.5 text-xs font-semibold text-primary-foreground hover:opacity-90"
            >
              <PlusIcon class="size-3.5" /> Add Rule
            </button>
          </div>
        </form>

        <div class="divide-y divide-border overflow-hidden rounded-xl border border-border bg-background/60">
          {breakpoints.length === 0 ? (
            <p class="px-3.5 py-4 text-xs text-muted-foreground">No breakpoint rules configured.</p>
          ) : (
            breakpoints.map((rule) => (
              <div key={rule.id} class="flex items-center justify-between gap-2 px-3.5 py-2.5 text-xs">
                <div class="min-w-0">
                  <div class="flex items-center gap-2">
                    <span class="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px]">
                      {rule.method || "ANY"}
                    </span>
                    <span class="truncate font-mono font-medium text-foreground">
                      {rule.path_pattern}
                    </span>
                  </div>
                  <p class="text-[11px] text-muted-foreground">{rule.name}</p>
                </div>
                <div class="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() =>
                      void upsertBreakpointRule({ ...rule, enabled: !rule.enabled }).then(onRefresh)
                    }
                    class={`rounded-full px-2 py-0.5 text-[10px] font-medium ${
                      rule.enabled
                        ? "bg-emerald-500/15 text-emerald-700 dark:text-emerald-400"
                        : "bg-muted text-muted-foreground"
                    }`}
                  >
                    {rule.enabled ? "Enabled" : "Paused"}
                  </button>
                  <button
                    type="button"
                    onClick={() => void deleteBreakpointRule(rule.id).then(onRefresh)}
                    class="rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-destructive"
                  >
                    <TrashIcon class="size-3.5" />
                  </button>
                </div>
              </div>
            ))
          )}
        </div>
      </section>

      {/* Right column: Local Mock Rules */}
      <section class="flex flex-col gap-3 rounded-2xl border border-border bg-card p-4">
        <div class="flex items-center justify-between">
          <h2 class="text-sm font-semibold text-foreground">Local Mock Rules</h2>
          <span class="rounded-full bg-muted px-2 py-0.5 font-mono text-[11px] text-muted-foreground">
            {mocks.length} active
          </span>
        </div>

        <form onSubmit={(e) => void addMock(e)} class="space-y-2 rounded-xl border border-border bg-background/60 p-3">
          <div class="text-xs font-medium text-foreground">New Mock Response</div>
          <div class="grid grid-cols-1 gap-2 sm:grid-cols-[90px_1fr_80px_80px]">
            <select
              value={mockMethod}
              onChange={(e) => setMockMethod((e.target as HTMLSelectElement).value)}
              class="rounded-lg border border-border bg-input px-2 py-1.5 font-mono text-xs text-foreground"
            >
              {["ANY", "GET", "POST", "PUT", "PATCH", "DELETE"].map((m) => (
                <option key={m} value={m}>
                  {m}
                </option>
              ))}
            </select>
            <input
              type="text"
              value={mockPath}
              onInput={(e) => setMockPath((e.target as HTMLInputElement).value)}
              placeholder="/api/mock/*"
              class="rounded-lg border border-border bg-input px-2.5 py-1.5 font-mono text-xs text-foreground"
            />
            <input
              type="number"
              value={mockStatus}
              onInput={(e) => setMockStatus(Number((e.target as HTMLInputElement).value) || 200)}
              title="HTTP status code"
              class="rounded-lg border border-border bg-input px-2 py-1.5 font-mono text-xs text-foreground"
            />
            <input
              type="number"
              value={mockDelay}
              onInput={(e) => setMockDelay(Number((e.target as HTMLInputElement).value) || 0)}
              title="Delay (ms)"
              placeholder="0ms"
              class="rounded-lg border border-border bg-input px-2 py-1.5 font-mono text-xs text-foreground"
            />
          </div>
          <textarea
            rows={3}
            value={mockBody}
            onInput={(e) => setMockBody((e.target as HTMLTextAreaElement).value)}
            placeholder='{"status":"mocked"}'
            class="w-full rounded-lg border border-border bg-input p-2 font-mono text-xs text-foreground"
          />
          <div class="flex justify-end">
            <button
              type="submit"
              class="inline-flex items-center gap-1 rounded-lg bg-primary px-3 py-1.5 text-xs font-semibold text-primary-foreground hover:opacity-90"
            >
              <PlusIcon class="size-3.5" /> Add Mock
            </button>
          </div>
        </form>

        <div class="divide-y divide-border overflow-hidden rounded-xl border border-border bg-background/60">
          {mocks.length === 0 ? (
            <p class="px-3.5 py-4 text-xs text-muted-foreground">
              No mock rules configured. Matching requests short-circuit before hitting localhost.
            </p>
          ) : (
            mocks.map((rule) => (
              <div key={rule.id} class="flex items-center justify-between gap-2 px-3.5 py-2.5 text-xs">
                <div class="min-w-0">
                  <div class="flex items-center gap-2">
                    <span class="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px]">
                      {rule.method || "ANY"}
                    </span>
                    <span class="truncate font-mono font-medium text-foreground">
                      {rule.path_pattern}
                    </span>
                    <span class="rounded bg-emerald-500/15 px-1.5 py-0.5 font-mono text-[10px] text-emerald-700 dark:text-emerald-400">
                      {rule.status}
                    </span>
                    {rule.delay_ms > 0 && (
                      <span class="font-mono text-[10px] text-muted-foreground">
                        +{rule.delay_ms}ms
                      </span>
                    )}
                  </div>
                  <p class="truncate font-mono text-[11px] text-muted-foreground">{rule.body}</p>
                </div>
                <div class="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() =>
                      void upsertMockRule({ ...rule, enabled: !rule.enabled }).then(onRefresh)
                    }
                    class={`rounded-full px-2 py-0.5 text-[10px] font-medium ${
                      rule.enabled
                        ? "bg-emerald-500/15 text-emerald-700 dark:text-emerald-400"
                        : "bg-muted text-muted-foreground"
                    }`}
                  >
                    {rule.enabled ? "Enabled" : "Off"}
                  </button>
                  <button
                    type="button"
                    onClick={() => void deleteMockRule(rule.id).then(onRefresh)}
                    class="rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-destructive"
                  >
                    <TrashIcon class="size-3.5" />
                  </button>
                </div>
              </div>
            ))
          )}
        </div>
      </section>
    </div>
  );
}
