import { useCallback, useEffect, useMemo, useRef, useState } from "preact/hooks";
import {
  clearRequests,
  connectInspectorEvents,
  fetchPausedScopes,
  fetchRequests,
  fetchStats,
  getBreakpointsGlobalStatus,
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
  XIcon,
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
  { id: "ALL", label: "All" },
  { id: "http", label: "HTTP" },
  { id: "web_socket", label: "WS" },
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
  const [breakpointsGlobalEnabled, setBreakpointsGlobalEnabled] = useState(true);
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
      const [items, st, scopes, bpRules, bpPaused, mockRules, bpGlobal] = await Promise.all([
        fetchRequests(signal),
        fetchStats(signal).catch(() => null),
        fetchPausedScopes(signal).catch(() => []),
        listBreakpointRules(signal).catch(() => []),
        listPausedRequests(signal).catch(() => []),
        listMockRules(signal).catch(() => []),
        getBreakpointsGlobalStatus(signal).catch(() => true),
      ]);
      setRequests(items);
      if (st) setStats(st);
      setPausedScopes(scopes);
      setBreakpoints(bpRules);
      setPausedRequests(bpPaused);
      setMocks(mockRules);
      setBreakpointsGlobalEnabled(bpGlobal);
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
      getBreakpointsGlobalStatus().then(setBreakpointsGlobalEnabled),
    ]).catch(() => {});
  }, []);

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
        } else if (evt.kind === "rules_changed") {
          void Promise.all([
            listBreakpointRules().then(setBreakpoints),
            getBreakpointsGlobalStatus().then(setBreakpointsGlobalEnabled),
          ]).catch(() => {});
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

  const hasActiveFilters =
    Boolean(search.trim()) ||
    methodFilter !== "ALL" ||
    statusFilter !== "ALL" ||
    kindFilter !== "ALL" ||
    scopeFilter !== "ALL";

  const clearFilters = () => {
    setSearch("");
    setMethodFilter("ALL");
    setStatusFilter("ALL");
    setKindFilter("ALL");
    setScopeFilter("ALL");
  };

  return (
    <div class="flex h-full flex-col bg-background text-foreground">
      {/* Slim Top Navigation Bar */}
      <header class="flex items-center justify-between gap-3 border-b border-border-subtle bg-card px-4 py-2.5">
        <div class="flex items-center gap-3.5">
          <div class="flex items-center gap-2">
            <TelporaMark class="h-5 w-8 text-foreground" />
            <span class="text-[15px] font-semibold tracking-tight text-text-heading lowercase">
              telpora
            </span>
            <span class="rounded-md bg-surface-recessed px-2 py-0.5 font-mono text-[10.5px] font-medium text-text-secondary">
              inspector
            </span>
          </div>

          <div
            role="tablist"
            aria-label="Inspector sections"
            class="inline-flex items-center gap-0.5 rounded-xl bg-surface-recessed p-1"
          >
            <button
              type="button"
              role="tab"
              aria-selected={view === "traffic"}
              onClick={() => setView("traffic")}
              class={`h-7 rounded-lg px-3 text-xs font-medium transition-all ${
                view === "traffic"
                  ? "bg-card text-text-heading shadow-xs"
                  : "text-text-secondary hover:text-text-title"
              }`}
            >
              Traffic
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={view === "intercept"}
              onClick={() => setView("intercept")}
              class={`inline-flex h-7 items-center gap-1.5 rounded-lg px-3 text-xs font-medium transition-all ${
                view === "intercept"
                  ? "bg-card text-text-heading shadow-xs"
                  : "text-text-secondary hover:text-text-title"
              }`}
            >
              <ShieldIcon class="size-3.5" />
              <span>Intercept</span>
              {pausedRequests.length > 0 && (
                <span class="rounded-full bg-warning-soft px-1.5 py-0.5 font-mono text-[10px] font-semibold text-warning leading-none">
                  {pausedRequests.length}
                </span>
              )}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={view === "diff"}
              onClick={() => setView("diff")}
              class={`inline-flex h-7 items-center gap-1.5 rounded-lg px-3 text-xs font-medium transition-all ${
                view === "diff"
                  ? "bg-card text-text-heading shadow-xs"
                  : "text-text-secondary hover:text-text-title"
              }`}
            >
              <DiffIcon class="size-3.5" />
              <span>Diff</span>
            </button>
          </div>
        </div>

        <div class="flex items-center gap-2">
          <button
            type="button"
            onClick={() => void handleToggleCapture()}
            title={capturePaused ? "Resume capture" : "Pause capture"}
            class="inline-flex h-8 items-center gap-2 rounded-xl bg-surface-recessed px-3 text-xs font-medium text-text-heading transition-colors hover:bg-surface-hover"
          >
            <span
              class={`size-2 rounded-full ${
                !connected
                  ? "bg-destructive"
                  : capturePaused
                    ? "bg-warning"
                    : "bg-success animate-pulse"
              }`}
            />
            {capturePaused ? (
              <PlayIcon class="size-3 text-text-secondary" />
            ) : (
              <PauseIcon class="size-3 text-text-secondary" />
            )}
            <span>
              {!connected ? "Reconnecting…" : capturePaused ? "Paused" : "Live"}
            </span>
            <span class="font-mono text-[11px] text-text-muted tabular-nums">
              {requests.length}
            </span>
          </button>

          <button
            type="button"
            disabled={clearing || requests.length === 0}
            onClick={() => void handleClear()}
            title="Clear captured requests"
            class="inline-flex h-8 items-center gap-1.5 rounded-xl bg-surface-recessed px-3 text-xs font-medium text-text-secondary transition-colors hover:bg-surface-hover hover:text-text-heading disabled:opacity-40"
          >
            <TrashIcon class="size-3.5" />
            <span>Clear</span>
          </button>

          <button
            type="button"
            onClick={toggleTheme}
            aria-label={dark ? "Switch to light theme" : "Switch to dark theme"}
            class="inline-flex size-8 items-center justify-center rounded-xl bg-surface-recessed text-text-secondary transition-colors hover:bg-surface-hover hover:text-text-heading"
          >
            {dark ? <SunIcon class="size-4" /> : <MoonIcon class="size-4" />}
          </button>
        </div>
      </header>

      {/* Dedicated Traffic Filter & Telemetry Sub-Toolbar */}
      {view === "traffic" && (
        <div class="space-y-2 border-b border-border-subtle bg-background px-4 py-2.5">
          <div class="flex flex-wrap items-center justify-between gap-2.5">
            <div class="flex min-w-0 flex-1 flex-wrap items-center gap-2">
              {/* Search input */}
              <div class="relative min-w-[200px] max-w-xs flex-1">
                <SearchIcon class="pointer-events-none absolute top-1/2 left-3 size-3.5 -translate-y-1/2 text-text-hint" />
                <input
                  ref={searchInputRef}
                  type="search"
                  value={search}
                  onInput={(e) => setSearch((e.target as HTMLInputElement).value)}
                  placeholder="Search path, provider, status…"
                  class="h-8 w-full rounded-xl bg-card pr-8 pl-8.5 text-xs text-text-heading placeholder:text-text-hint focus:ring-2 focus:ring-ring focus:outline-none"
                />
                {search ? (
                  <button
                    type="button"
                    aria-label="Clear search"
                    onClick={() => setSearch("")}
                    class="absolute top-1/2 right-2 -translate-y-1/2 rounded-md p-0.5 text-text-hint hover:text-text-heading"
                  >
                    <XIcon class="size-3" />
                  </button>
                ) : (
                  <kbd class="pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 rounded bg-surface-recessed px-1.5 py-0.5 font-mono text-[10px] text-text-hint">
                    /
                  </kbd>
                )}
              </div>

              {/* Kind pills */}
              <div class="inline-flex shrink-0 items-center gap-0.5 rounded-xl bg-card p-1" role="group" aria-label="Filter by protocol kind">
                {KINDS.map((k) => (
                  <button
                    key={k.id}
                    type="button"
                    onClick={() => setKindFilter(k.id)}
                    class={`h-6 shrink-0 whitespace-nowrap rounded-lg px-2 text-[11px] font-medium transition-colors ${
                      kindFilter === k.id
                        ? "bg-primary text-primary-foreground"
                        : "text-text-secondary hover:text-text-heading"
                    }`}
                  >
                    {k.label}
                  </button>
                ))}
              </div>

              {/* Method pills */}
              <div class="inline-flex shrink-0 items-center gap-0.5 rounded-xl bg-card p-1" role="group" aria-label="Filter by HTTP method">
                {METHODS.map((m) => (
                  <button
                    key={m}
                    type="button"
                    onClick={() => setMethodFilter(m)}
                    class={`h-6 shrink-0 whitespace-nowrap rounded-lg px-2 font-mono text-[11px] font-medium transition-colors ${
                      methodFilter === m
                        ? "bg-primary text-primary-foreground"
                        : "text-text-secondary hover:text-text-heading"
                    }`}
                  >
                    {m === "ALL" ? "Any" : m}
                  </button>
                ))}
              </div>

              {/* Status pills */}
              <div class="inline-flex shrink-0 items-center gap-0.5 rounded-xl bg-card p-1" role="group" aria-label="Filter by HTTP status">
                {STATUSES.map((s) => (
                  <button
                    key={s}
                    type="button"
                    onClick={() => setStatusFilter(s)}
                    class={`h-6 shrink-0 whitespace-nowrap rounded-lg px-2 font-mono text-[11px] font-medium transition-colors ${
                      statusFilter === s
                        ? "bg-primary text-primary-foreground"
                        : "text-text-secondary hover:text-text-heading"
                    }`}
                  >
                    {s === "ALL" ? "All" : s}
                  </button>
                ))}
              </div>

              {hasActiveFilters && (
                <button
                  type="button"
                  onClick={clearFilters}
                  class="shrink-0 whitespace-nowrap rounded-lg px-2 py-1 text-xs font-medium text-text-secondary transition-colors hover:bg-card hover:text-text-heading"
                >
                  Reset
                </button>
              )}
            </div>

            {/* Inline Telemetry Summary */}
            {stats && (
              <div class="hidden shrink-0 items-center gap-3 font-mono text-[11px] text-text-secondary xl:flex tabular-nums">
                <span>
                  4xx{" "}
                  <strong class={stats.errors_4xx > 0 ? "text-warning" : "text-text-heading"}>
                    {stats.errors_4xx}
                  </strong>
                </span>
                <span>
                  5xx{" "}
                  <strong class={stats.errors_5xx > 0 ? "text-destructive" : "text-text-heading"}>
                    {stats.errors_5xx}
                  </strong>
                </span>
                {stats.mocked_entries > 0 && (
                  <span>
                    Mock <strong class="text-text-heading">{stats.mocked_entries}</strong>
                  </span>
                )}
                <span>
                  Avg <strong class="text-text-heading">{formatDuration(stats.avg_duration_ms)}</strong>
                </span>
              </div>
            )}
          </div>

          {/* Dedicated scrollable tunnel scope strip (zero wrapping or viewport overflow) */}
          {availableScopes.length > 1 && (
            <div
              class="flex max-w-full items-center gap-1 overflow-x-auto pb-0.5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
              role="group"
              aria-label="Filter by tunnel"
            >
              <button
                type="button"
                onClick={() => setScopeFilter("ALL")}
                class={`h-6 shrink-0 whitespace-nowrap rounded-lg px-2.5 text-[11px] font-medium transition-colors ${
                  scopeFilter === "ALL"
                    ? "bg-primary text-primary-foreground"
                    : "bg-card text-text-secondary hover:text-text-heading"
                }`}
              >
                All Tunnels
              </button>
              {availableScopes.map((scope) => (
                <button
                  key={scope}
                  type="button"
                  title={scope}
                  onClick={() => setScopeFilter(scope)}
                  class={`h-6 max-w-[200px] shrink-0 truncate whitespace-nowrap rounded-lg px-2.5 font-mono text-[11px] font-medium transition-colors ${
                    scopeFilter === scope
                      ? "bg-primary text-primary-foreground"
                      : "bg-card text-text-secondary hover:text-text-heading"
                  }`}
                >
                  {scope}
                </button>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Main Workspace */}
      {view === "intercept" ? (
        <div class="min-h-0 flex-1">
          <InterceptPanel
            breakpoints={breakpoints}
            paused={pausedRequests}
            mocks={mocks}
            globalEnabled={breakpointsGlobalEnabled}
            onGlobalEnabledChange={setBreakpointsGlobalEnabled}
            onRefresh={refreshIntercept}
          />
        </div>
      ) : view === "diff" ? (
        <main class="min-h-0 flex-1 p-4">
          <div class="h-full overflow-hidden rounded-2xl bg-card">
            <ResponseDiff
              requests={requests}
              initialLeftId={diffLeftId}
              initialRightId={diffRightId}
            />
          </div>
        </main>
      ) : (
        <main class="grid min-h-0 flex-1 grid-cols-1 gap-4 p-4 pt-3 md:grid-cols-[372px_1fr] lg:grid-cols-[412px_1fr]">
          <section class="flex min-h-0 flex-col overflow-hidden rounded-2xl bg-card">
            <div class="flex items-center justify-between border-b border-border-subtle px-4 py-2.5 text-xs font-medium text-text-secondary">
              <span>Requests</span>
              <span class="font-mono text-[11px] text-text-muted tabular-nums">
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

          <section class="flex min-h-0 flex-col overflow-hidden rounded-2xl bg-card">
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
