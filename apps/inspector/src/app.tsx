import { useCallback, useEffect, useMemo, useRef, useState } from "preact/hooks";
import {
  clearRequests,
  connectInspectorEvents,
  fetchPausedScopes,
  fetchRequests,
  fetchStats,
  listBreakpointRules,
  listMockRules,
  listPausedRequests,
  replayModified,
  replayRequest,
  toggleCapturePaused,
  type ReplayModifiedInput,
} from "./api";
import { InterceptPanel } from "./components/intercept-panel";
import { RequestDetail } from "./components/request-detail";
import { RequestList } from "./components/request-list";
import { ResponseDiff } from "./components/response-diff";
import { formatDuration } from "./format";
import {
  DiffIcon,
  MoonIcon,
  PauseIcon,
  PlayIcon,
  SearchIcon,
  ShieldIcon,
  SunIcon,
  TelporaMark,
  TrashIcon,
} from "./icons";
import {
  normalizeRequest,
  type BreakpointRule,
  type CapturedRequest,
  type InspectorEvent,
  type KindFilter,
  type MethodFilter,
  type MockRule,
  type PausedRequest,
  type StatusFilter,
  type TrafficStats,
} from "./types";

const METHODS: MethodFilter[] = ["ALL", "GET", "POST", "PUT", "PATCH", "DELETE"];
const STATUSES: StatusFilter[] = ["ALL", "2xx", "3xx", "4xx", "5xx"];
const KINDS: Array<{ id: KindFilter; label: string }> = [
  { id: "ALL", label: "Kind: All" },
  { id: "http", label: "HTTP" },
  { id: "web_socket", label: "WebSocket" },
  { id: "sse", label: "SSE" },
];

type MainView = "traffic" | "intercept" | "diff";

function matchesStatus(status: number, filter: StatusFilter): boolean {
  if (filter === "ALL") return true;
  if (filter === "2xx") return status >= 200 && status < 300;
  if (filter === "3xx") return status >= 300 && status < 400;
  if (filter === "4xx") return status >= 400 && status < 500;
  if (filter === "5xx") return status >= 500;
  return true;
}

export function App() {
  const [view, setView] = useState<MainView>("traffic");
  const [requests, setRequests] = useState<CapturedRequest[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [diffLeftId, setDiffLeftId] = useState<string | null>(null);
  const [diffRightId, setDiffRightId] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [methodFilter, setMethodFilter] = useState<MethodFilter>("ALL");
  const [statusFilter, setStatusFilter] = useState<StatusFilter>("ALL");
  const [kindFilter, setKindFilter] = useState<KindFilter>("ALL");
  const [scopeFilter, setScopeFilter] = useState<string>("ALL");
  const [connected, setConnected] = useState(false);
  const [pausedScopes, setPausedScopes] = useState<string[]>([]);
  const [stats, setStats] = useState<TrafficStats | null>(null);
  const [breakpoints, setBreakpoints] = useState<BreakpointRule[]>([]);
  const [pausedRequests, setPausedRequests] = useState<PausedRequest[]>([]);
  const [mocks, setMocks] = useState<MockRule[]>([]);
  const [replaying, setReplaying] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [replayMessage, setReplayMessage] = useState<string | null>(null);
  const [dark, setDark] = useState(() =>
    typeof document !== "undefined"
      ? document.documentElement.classList.contains("dark")
      : true,
  );

  const searchInputRef = useRef<HTMLInputElement>(null);

  const hydrateAll = useCallback(async (signal?: AbortSignal) => {
    try {
      const [items, st, scopes, bpRules, bpPaused, mockRules] = await Promise.all([
        fetchRequests(signal),
        fetchStats(signal).catch(() => null),
        fetchPausedScopes(signal).catch(() => []),
        listBreakpointRules(signal).catch(() => []),
        listPausedRequests(signal).catch(() => []),
        listMockRules(signal).catch(() => []),
      ]);
      setRequests(items);
      if (st) setStats(st);
      setPausedScopes(scopes);
      setBreakpoints(bpRules);
      setPausedRequests(bpPaused);
      setMocks(mockRules);
      setSelectedId((prev) => {
        if (prev && items.some((r) => r.id === prev)) return prev;
        return items[0]?.id ?? null;
      });
    } catch (err) {
      if ((err as Error).name === "AbortError") return;
    }
  }, []);

  const refreshIntercept = useCallback(() => {
    void Promise.all([
      listBreakpointRules().then(setBreakpoints),
      listPausedRequests().then(setPausedRequests),
      listMockRules().then(setMocks),
      fetchStats().then(setStats),
    ]).catch(() => {});
  }, []);

  // Zero-polling live WebSocket push stream
  useEffect(() => {
    const controller = new AbortController();
    void hydrateAll(controller.signal);

    const disconnect = connectInspectorEvents({
      onOpen: () => {
        setConnected(true);
        void hydrateAll();
      },
      onClose: () => {
        setConnected(false);
      },
      onEvent: (evt: InspectorEvent) => {
        if (evt.kind === "entry_recorded") {
          const parsed = normalizeRequest(evt.entry);
          if (!parsed) return;
          setRequests((prev) => {
            const without = prev.filter((item) => item.id !== parsed.id);
            return [parsed, ...without].slice(0, 500);
          });
          setSelectedId((prev) => prev ?? parsed.id);
          void fetchStats().then(setStats).catch(() => {});
        } else if (evt.kind === "entry_updated") {
          const parsed = normalizeRequest(evt.entry);
          if (!parsed) return;
          setRequests((prev) =>
            prev.map((item) => (item.id === parsed.id ? parsed : item)),
          );
        } else if (evt.kind === "ws_frame") {
          setRequests((prev) =>
            prev.map((item) =>
              item.id === evt.entry_id
                ? { ...item, wsFrames: [...item.wsFrames, evt.frame] }
                : item,
            ),
          );
        } else if (evt.kind === "sse_event") {
          setRequests((prev) =>
            prev.map((item) =>
              item.id === evt.entry_id
                ? { ...item, sseEvents: [...item.sseEvents, evt.event] }
                : item,
            ),
          );
        } else if (evt.kind === "breakpoint_hit") {
          setPausedRequests((prev) => [
            evt.paused,
            ...prev.filter((p) => p.id !== evt.paused.id),
          ]);
        } else if (evt.kind === "breakpoint_resolved") {
          setPausedRequests((prev) => prev.filter((p) => p.id !== evt.pause_id));
        } else if (evt.kind === "cleared") {
          if (!evt.tunnel) {
            setRequests([]);
            setSelectedId(null);
          } else {
            setRequests((prev) =>
              prev.filter((r) => r.scopeKey !== evt.tunnel && r.routeId !== evt.tunnel),
            );
          }
          void fetchStats().then(setStats).catch(() => {});
        } else if (evt.kind === "capture_paused_changed") {
          setPausedScopes(evt.paused_scopes);
        }
      },
    });

    return () => {
      controller.abort();
      disconnect();
    };
  }, [hydrateAll]);

  // Press "/" to focus search
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (
        e.key === "/" &&
        document.activeElement?.tagName !== "INPUT" &&
        document.activeElement?.tagName !== "TEXTAREA"
      ) {
        e.preventDefault();
        searchInputRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const toggleTheme = () => {
    const next = !dark;
    setDark(next);
    document.documentElement.classList.toggle("dark", next);
    try {
      localStorage.setItem("telpora-inspector-theme", next ? "dark" : "light");
    } catch {
      // ignore storage errors
    }
  };

  const availableScopes = useMemo(() => {
    const set = new Set<string>();
    for (const r of requests) {
      if (r.scopeKey) set.add(r.scopeKey);
    }
    return Array.from(set).sort();
  }, [requests]);

  const activeScopeKey = scopeFilter === "ALL" ? "*" : scopeFilter;
  const capturePaused =
    pausedScopes.includes("*") || pausedScopes.includes(activeScopeKey);

  const handleToggleCapture = async () => {
    try {
      const next = await toggleCapturePaused(activeScopeKey, !capturePaused);
      setPausedScopes(next);
    } catch {
      // ignore
    }
  };

  const filteredRequests = useMemo(() => {
    const q = search.trim().toLowerCase();
    return requests.filter((req) => {
      if (scopeFilter !== "ALL" && req.scopeKey !== scopeFilter) return false;
      if (methodFilter !== "ALL" && req.method !== methodFilter) return false;
      if (kindFilter !== "ALL" && req.kind !== kindFilter) return false;
      if (!matchesStatus(req.status, statusFilter)) return false;
      if (!q) return true;
      const haystack = [
        req.method,
        req.path,
        req.query,
        String(req.status),
        req.scopeKey,
        req.webhook?.provider ?? "",
        req.webhook?.eventType ?? "",
      ]
        .join(" ")
        .toLowerCase();
      return haystack.includes(q);
    });
  }, [requests, scopeFilter, search, methodFilter, kindFilter, statusFilter]);

  const selectedRequest = useMemo(
    () =>
      filteredRequests.find((r) => r.id === selectedId) ??
      requests.find((r) => r.id === selectedId) ??
      null,
    [filteredRequests, requests, selectedId],
  );

  const handleReplay = async (id: string) => {
    setReplaying(true);
    setReplayMessage(null);
    try {
      const result = await replayRequest(id);
      setReplayMessage(
        result.status
          ? `Replayed to localhost → HTTP ${result.status}`
          : "Request replayed to localhost",
      );
      if (result.id) setSelectedId(result.id);
    } catch (err) {
      setReplayMessage((err as Error).message || "Replay failed");
    } finally {
      setReplaying(false);
    }
  };

  const handleReplayModified = async (payload: ReplayModifiedInput) => {
    setReplaying(true);
    setReplayMessage(null);
    try {
      const result = await replayModified(payload);
      setReplayMessage(
        result.status
          ? `Modified replay → HTTP ${result.status}`
          : "Modified request sent",
      );
      if (result.id) setSelectedId(result.id);
    } catch (err) {
      setReplayMessage((err as Error).message || "Modified replay failed");
    } finally {
      setReplaying(false);
    }
  };

  const handleClear = async () => {
    setClearing(true);
    setReplayMessage(null);
    try {
      await clearRequests();
      setRequests([]);
      setSelectedId(null);
    } finally {
      setClearing(false);
    }
  };

  const handleCompare = (id: string) => {
    setDiffLeftId(id);
    const other = requests.find((r) => r.id !== id)?.id ?? id;
    setDiffRightId(other);
    setView("diff");
  };

  return (
    <div class="flex h-full flex-col bg-background text-foreground">
      {/* Top navigation bar */}
      <header class="flex flex-wrap items-center justify-between gap-3 border-b border-border bg-card px-4 py-2.5">
        <div class="flex items-center gap-3">
          <div class="flex items-center gap-2">
            <TelporaMark class="h-5 w-9 text-foreground" />
            <span class="text-sm font-semibold tracking-tight text-foreground">telpora</span>
            <span class="rounded-md bg-muted px-1.5 py-0.5 font-mono text-[10px] font-medium text-muted-foreground">
              inspector
            </span>
          </div>

          <div class="inline-flex rounded-xl bg-muted p-0.5">
            <button
              type="button"
              onClick={() => setView("traffic")}
              class={`rounded-lg px-2.5 py-1 text-xs font-medium transition-colors ${
                view === "traffic"
                  ? "bg-card text-foreground shadow-xs"
                  : "text-muted-foreground hover:text-foreground"
              }`}
            >
              Traffic
            </button>
            <button
              type="button"
              onClick={() => setView("intercept")}
              class={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-colors ${
                view === "intercept"
                  ? "bg-card text-foreground shadow-xs"
                  : "text-muted-foreground hover:text-foreground"
              }`}
            >
              <ShieldIcon class="size-3" />
              <span>Intercept</span>
              {pausedRequests.length > 0 && (
                <span class="rounded-full bg-amber-500 px-1.5 py-0.2 font-mono text-[10px] font-bold text-black">
                  {pausedRequests.length}
                </span>
              )}
            </button>
            <button
              type="button"
              onClick={() => setView("diff")}
              class={`inline-flex items-center gap-1 rounded-lg px-2.5 py-1 text-xs font-medium transition-colors ${
                view === "diff"
                  ? "bg-card text-foreground shadow-xs"
                  : "text-muted-foreground hover:text-foreground"
              }`}
            >
              <DiffIcon class="size-3" />
              <span>Diff</span>
            </button>
          </div>

          <button
            type="button"
            onClick={() => void handleToggleCapture()}
            title={capturePaused ? "Resume capture" : "Pause capture"}
            class="inline-flex items-center gap-1.5 rounded-full border border-border bg-background px-2.5 py-1 text-[11px] font-medium text-foreground transition-colors hover:bg-accent"
          >
            <span
              class={`size-1.5 rounded-full ${
                !connected
                  ? "bg-destructive"
                  : capturePaused
                    ? "bg-amber-500"
                    : "bg-[var(--brand-accent)]"
              }`}
            />
            {capturePaused ? (
              <PlayIcon class="size-3 text-muted-foreground" />
            ) : (
              <PauseIcon class="size-3 text-muted-foreground" />
            )}
            <span>
              {!connected ? "Reconnecting…" : capturePaused ? "Capture Paused" : "Live Push"}
            </span>
            <span class="font-mono text-muted-foreground tabular-nums">({requests.length})</span>
          </button>
        </div>

        {/* Filters & utility actions */}
        <div class="flex flex-1 flex-wrap items-center justify-end gap-2">
          {view === "traffic" && (
            <>
              <div class="relative min-w-[170px] max-w-xs flex-1">
                <SearchIcon class="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
                <input
                  ref={searchInputRef}
                  type="search"
                  value={search}
                  onInput={(e) => setSearch((e.target as HTMLInputElement).value)}
                  placeholder="Filter path, provider, status… (/)"
                  class="w-full rounded-lg border border-border bg-input py-1.5 pr-3 pl-8 text-xs text-foreground placeholder:text-muted-foreground focus:border-ring focus:outline-none"
                />
              </div>

              {availableScopes.length > 1 && (
                <select
                  aria-label="Filter by tunnel"
                  value={scopeFilter}
                  onChange={(e) => setScopeFilter((e.target as HTMLSelectElement).value)}
                  class="rounded-lg border border-border bg-input px-2.5 py-1.5 font-mono text-xs text-foreground"
                >
                  <option value="ALL">Tunnel: All</option>
                  {availableScopes.map((s) => (
                    <option key={s} value={s}>
                      {s}
                    </option>
                  ))}
                </select>
              )}

              <select
                aria-label="Filter by kind"
                value={kindFilter}
                onChange={(e) => setKindFilter((e.target as HTMLSelectElement).value as KindFilter)}
                class="rounded-lg border border-border bg-input px-2 py-1.5 font-mono text-xs text-foreground"
              >
                {KINDS.map((k) => (
                  <option key={k.id} value={k.id}>
                    {k.label}
                  </option>
                ))}
              </select>

              <select
                aria-label="Filter by HTTP method"
                value={methodFilter}
                onChange={(e) =>
                  setMethodFilter((e.target as HTMLSelectElement).value as MethodFilter)
                }
                class="rounded-lg border border-border bg-input px-2 py-1.5 font-mono text-xs text-foreground"
              >
                {METHODS.map((m) => (
                  <option key={m} value={m}>
                    {m === "ALL" ? "Method: All" : m}
                  </option>
                ))}
              </select>

              <select
                aria-label="Filter by HTTP status"
                value={statusFilter}
                onChange={(e) =>
                  setStatusFilter((e.target as HTMLSelectElement).value as StatusFilter)
                }
                class="rounded-lg border border-border bg-input px-2 py-1.5 font-mono text-xs text-foreground"
              >
                {STATUSES.map((s) => (
                  <option key={s} value={s}>
                    {s === "ALL" ? "Status: All" : s}
                  </option>
                ))}
              </select>
            </>
          )}

          <button
            type="button"
            disabled={clearing || requests.length === 0}
            onClick={() => void handleClear()}
            title="Clear captured requests"
            class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-background px-2.5 py-1.5 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:opacity-40"
          >
            <TrashIcon class="size-3.5" />
            <span>Clear</span>
          </button>

          <button
            type="button"
            onClick={toggleTheme}
            aria-label={dark ? "Switch to light theme" : "Switch to dark theme"}
            class="inline-flex size-8 items-center justify-center rounded-lg border border-border bg-background text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          >
            {dark ? <SunIcon class="size-4" /> : <MoonIcon class="size-4" />}
          </button>
        </div>
      </header>

      {/* Live stats strip */}
      {stats && (
        <div class="flex flex-wrap items-center gap-4 border-b border-border bg-card/50 px-4 py-1.5 font-mono text-[11px] text-muted-foreground">
          <span>
            Total: <strong class="text-foreground">{stats.total_entries}</strong>
          </span>
          <span>
            4xx:{" "}
            <strong class={stats.errors_4xx > 0 ? "text-amber-500" : "text-foreground"}>
              {stats.errors_4xx}
            </strong>
          </span>
          <span>
            5xx:{" "}
            <strong class={stats.errors_5xx > 0 ? "text-red-500" : "text-foreground"}>
              {stats.errors_5xx}
            </strong>
          </span>
          <span>
            WS: <strong class="text-foreground">{stats.ws_entries}</strong>
          </span>
          <span>
            SSE: <strong class="text-foreground">{stats.sse_entries}</strong>
          </span>
          <span>
            Mocked: <strong class="text-foreground">{stats.mocked_entries}</strong>
          </span>
          <span>
            Avg: <strong class="text-foreground">{formatDuration(stats.avg_duration_ms)}</strong>
          </span>
        </div>
      )}

      {/* Main Workspace */}
      {view === "intercept" ? (
        <div class="min-h-0 flex-1">
          <InterceptPanel
            breakpoints={breakpoints}
            paused={pausedRequests}
            mocks={mocks}
            onRefresh={refreshIntercept}
          />
        </div>
      ) : view === "diff" ? (
        <main class="min-h-0 flex-1 p-3">
          <div class="h-full overflow-hidden rounded-2xl border border-border bg-card">
            <ResponseDiff
              requests={requests}
              initialLeftId={diffLeftId}
              initialRightId={diffRightId}
            />
          </div>
        </main>
      ) : (
        <main class="grid min-h-0 flex-1 grid-cols-1 gap-3 p-3 md:grid-cols-[380px_1fr] lg:grid-cols-[420px_1fr]">
          <section class="flex min-h-0 flex-col overflow-hidden rounded-2xl border border-border bg-card">
            <div class="flex items-center justify-between border-b border-border px-3.5 py-2 text-[11px] font-medium text-muted-foreground">
              <span>Requests</span>
              <span class="font-mono tabular-nums">
                {filteredRequests.length}
                {filteredRequests.length !== requests.length ? ` / ${requests.length}` : ""}
              </span>
            </div>
            <div class="min-h-0 flex-1 overflow-y-auto">
              <RequestList
                requests={filteredRequests}
                totalCount={requests.length}
                selectedId={selectedRequest?.id ?? null}
                onSelect={(id) => {
                  setSelectedId(id);
                  setReplayMessage(null);
                }}
              />
            </div>
          </section>

          <section class="flex min-h-0 flex-col overflow-hidden rounded-2xl border border-border bg-card">
            <RequestDetail
              request={selectedRequest}
              replaying={replaying}
              replayMessage={replayMessage}
              onReplay={(id) => void handleReplay(id)}
              onReplayModified={handleReplayModified}
              onCompare={handleCompare}
            />
          </section>
        </main>
      )}
    </div>
  );
}
