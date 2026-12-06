import { useCallback, useEffect, useMemo, useRef, useState } from "preact/hooks";
import { clearRequests, fetchRequests, replayRequest } from "./api";
import { RequestDetail } from "./components/request-detail";
import { RequestList } from "./components/request-list";
import {
  MoonIcon,
  PauseIcon,
  PlayIcon,
  SearchIcon,
  SunIcon,
  TelporaMark,
  TrashIcon,
} from "./icons";
import type { CapturedRequest, MethodFilter, StatusFilter } from "./types";

const METHODS: MethodFilter[] = ["ALL", "GET", "POST", "PUT", "PATCH", "DELETE"];
const STATUSES: StatusFilter[] = ["ALL", "2xx", "3xx", "4xx", "5xx"];
const POLL_INTERVAL_MS = 1500;

function matchesStatus(status: number, filter: StatusFilter): boolean {
  if (filter === "ALL") return true;
  if (filter === "2xx") return status >= 200 && status < 300;
  if (filter === "3xx") return status >= 300 && status < 400;
  if (filter === "4xx") return status >= 400 && status < 500;
  if (filter === "5xx") return status >= 500;
  return true;
}

export function App() {
  const [requests, setRequests] = useState<CapturedRequest[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [methodFilter, setMethodFilter] = useState<MethodFilter>("ALL");
  const [statusFilter, setStatusFilter] = useState<StatusFilter>("ALL");
  const [live, setLive] = useState(true);
  const [connected, setConnected] = useState(true);
  const [replaying, setReplaying] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [replayMessage, setReplayMessage] = useState<string | null>(null);
  const [dark, setDark] = useState(() =>
    typeof document !== "undefined"
      ? document.documentElement.classList.contains("dark")
      : true,
  );

  const searchInputRef = useRef<HTMLInputElement>(null);

  const loadRequests = useCallback(async (signal?: AbortSignal) => {
    try {
      const items = await fetchRequests(signal);
      setConnected(true);
      setRequests(items);
      setSelectedId((prev) => {
        if (prev && items.some((r) => r.id === prev)) return prev;
        return items[0]?.id ?? null;
      });
    } catch (err) {
      if ((err as Error).name === "AbortError") return;
      setConnected(false);
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void loadRequests(controller.signal);

    if (!live) {
      return () => controller.abort();
    }

    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") {
        void loadRequests();
      }
    }, POLL_INTERVAL_MS);

    return () => {
      controller.abort();
      window.clearInterval(timer);
    };
  }, [live, loadRequests]);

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

  const filteredRequests = useMemo(() => {
    const q = search.trim().toLowerCase();
    return requests.filter((req) => {
      if (methodFilter !== "ALL" && req.method !== methodFilter) return false;
      if (!matchesStatus(req.status, statusFilter)) return false;
      if (!q) return true;
      const haystack = [
        req.method,
        req.path,
        req.query,
        String(req.status),
        req.webhook?.provider ?? "",
        req.webhook?.eventType ?? "",
      ]
        .join(" ")
        .toLowerCase();
      return haystack.includes(q);
    });
  }, [requests, search, methodFilter, statusFilter]);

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
      await loadRequests();
      if (result.id) setSelectedId(result.id);
    } catch (err) {
      setReplayMessage((err as Error).message || "Replay failed");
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
    } catch {
      setConnected(false);
    } finally {
      setClearing(false);
    }
  };

  return (
    <div class="flex h-full flex-col bg-background text-foreground">
      {/* Top navigation & filter bar */}
      <header class="flex flex-wrap items-center justify-between gap-3 border-b border-border bg-card px-4 py-2.5">
        <div class="flex items-center gap-3">
          <div class="flex items-center gap-2">
            <TelporaMark class="h-5 w-9 text-foreground" />
            <span class="text-sm font-semibold tracking-tight text-foreground">telpora</span>
            <span class="rounded-md bg-muted px-1.5 py-0.5 font-mono text-[10px] font-medium text-muted-foreground">
              inspector
            </span>
          </div>

          <button
            type="button"
            onClick={() => setLive((v) => !v)}
            title={live ? "Pause live polling" : "Resume live polling"}
            class="inline-flex items-center gap-1.5 rounded-full border border-border bg-background px-2.5 py-1 text-[11px] font-medium text-foreground transition-colors hover:bg-accent"
          >
            <span
              class={`size-1.5 rounded-full ${
                !connected
                  ? "bg-destructive"
                  : live
                    ? "bg-[var(--brand-accent)]"
                    : "bg-muted-foreground"
              }`}
            />
            {live ? <PauseIcon class="size-3 text-muted-foreground" /> : <PlayIcon class="size-3 text-muted-foreground" />}
            <span>{!connected ? "Offline" : live ? "Live" : "Paused"}</span>
            <span class="font-mono text-muted-foreground tabular-nums">({requests.length})</span>
          </button>
        </div>

        {/* Search & filters */}
        <div class="flex flex-1 flex-wrap items-center justify-end gap-2">
          <div class="relative min-w-[180px] max-w-xs flex-1">
            <SearchIcon class="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <input
              ref={searchInputRef}
              type="search"
              value={search}
              onInput={(e) => setSearch((e.target as HTMLInputElement).value)}
              placeholder="Filter path, webhook, status… (/)"
              class="w-full rounded-lg border border-border bg-input py-1.5 pr-3 pl-8 text-xs text-foreground placeholder:text-muted-foreground focus:border-ring focus:outline-none"
            />
          </div>

          <select
            aria-label="Filter by HTTP method"
            value={methodFilter}
            onChange={(e) => setMethodFilter((e.target as HTMLSelectElement).value as MethodFilter)}
            class="rounded-lg border border-border bg-input px-2.5 py-1.5 font-mono text-xs text-foreground focus:border-ring focus:outline-none"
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
            onChange={(e) => setStatusFilter((e.target as HTMLSelectElement).value as StatusFilter)}
            class="rounded-lg border border-border bg-input px-2.5 py-1.5 font-mono text-xs text-foreground focus:border-ring focus:outline-none"
          >
            {STATUSES.map((s) => (
              <option key={s} value={s}>
                {s === "ALL" ? "Status: All" : s}
              </option>
            ))}
          </select>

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

      {/* Main split workspace */}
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
          />
        </section>
      </main>
    </div>
  );
}
