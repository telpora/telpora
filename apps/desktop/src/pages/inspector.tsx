import { useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowCounterClockwiseIcon,
  ArrowUpRightIcon,
  ArrowsLeftRightIcon,
  CopyIcon,
  MagnifyingGlassIcon,
  PauseIcon,
  PencilSimpleIcon,
  PlayIcon,
  SparkleIcon,
  TrashIcon,
  XIcon,
} from "@phosphor-icons/react";
import type {
  AiCopilotConfig,
  CapturedExchange,
  EntryDiffResult,
  ManagedTunnel,
  TrafficStats,
} from "@telpora/shared";
import {
  AlertBanner,
  Badge,
  Button,
  CodeInput,
  CopyButton,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  EmptyState,
  FilterGroup,
  KeyValueInput,
  Modal,
  PageHeader,
  SelectInput,
  StatusBadge,
  SwitchInput,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  TextInput,
  detectCodeLanguage,
  toast,
  type KeyValuePair,
} from "@telpora/ui";
import { AiStreamViewer } from "../components/ai-stream-viewer";
import {
  decodeUtf8Bytes,
  encodeUtf8Bytes,
  formatBytes,
  formatDuration,
  formatUnixMs,
  tryPrettyJson,
} from "../lib/format";
import { ipc, writeClipboardText } from "../lib/ipc";

interface InspectorPageProps {
  entries: CapturedExchange[];
  tunnels?: ManagedTunnel[];
  stats: TrafficStats | null;
  pausedScopes: string[];
  aiConfig: AiCopilotConfig | null;
  embedded?: boolean;
  initialScopeFilter?: string | null;
  initialEntryId?: string | null;
  onOpenTunnelDetail?: (tunnelId: string) => void;
  onRefresh: () => void;
  onSaveGeneratedDecoder?: (toml: string) => void;
}

type ResourceMode =
  | "all"
  | "fetch"
  | "doc"
  | "js"
  | "css"
  | "img"
  | "media"
  | "font"
  | "ws"
  | "sse"
  | "webhook"
  | "other";

const RESOURCE_MODES: Array<{ id: ResourceMode; label: string }> = [
  { id: "all", label: "All" },
  { id: "fetch", label: "Fetch/XHR" },
  { id: "doc", label: "Doc" },
  { id: "js", label: "JS" },
  { id: "css", label: "CSS" },
  { id: "img", label: "Img" },
  { id: "media", label: "Media" },
  { id: "font", label: "Font" },
  { id: "ws", label: "WS" },
  { id: "sse", label: "SSE" },
  { id: "webhook", label: "Webhook" },
  { id: "other", label: "Other" },
];

const EXPORT_FORMATS = [
  { id: "curl", label: "cURL" },
  { id: "httpie", label: "HTTPie" },
  { id: "fetch", label: "JavaScript fetch()" },
  { id: "har", label: "HAR 1.2 (JSON)" },
  { id: "pest", label: "Laravel Pest test" },
  { id: "reqwest", label: "Rust reqwest" },
  { id: "ai_markdown", label: "Copy for AI (Redacted)" },
];

function findHeader(headers: Array<[string, string]>, name: string): string {
  const lower = name.toLowerCase();
  for (const [k, v] of headers) {
    if (k.toLowerCase() === lower) return v;
  }
  return "";
}

function classifyResource(entry: CapturedExchange): ResourceMode {
  if (entry.decoded_webhook) return "webhook";
  if (entry.kind === "web_socket") return "ws";
  if (entry.kind === "sse") return "sse";

  const ct = findHeader(entry.response_headers, "content-type").toLowerCase();
  if (ct.includes("application/json") || ct.includes("application/graphql")) return "fetch";
  if (ct.includes("text/html")) return "doc";
  if (ct.includes("javascript") || ct.includes("ecmascript")) return "js";
  if (ct.includes("text/css")) return "css";
  if (ct.startsWith("image/")) return "img";
  if (ct.startsWith("audio/") || ct.startsWith("video/")) return "media";
  if (ct.startsWith("font/") || ct.includes("woff")) return "font";

  const path = entry.path.split("?")[0].toLowerCase();
  if (path.endsWith(".js") || path.endsWith(".mjs") || path.endsWith(".ts")) return "js";
  if (path.endsWith(".css")) return "css";
  if (/\.(png|jpe?g|gif|svg|webp|ico)$/.test(path)) return "img";
  if (/\.(woff2?|ttf|otf|eot)$/.test(path)) return "font";
  return "other";
}

function splitPathAndQuery(rawPath: string): { path: string; params: KeyValuePair[] } {
  const idx = rawPath.indexOf("?");
  if (idx === -1) return { path: rawPath, params: [] };
  const path = rawPath.slice(0, idx);
  const qs = new URLSearchParams(rawPath.slice(idx + 1));
  const params: KeyValuePair[] = [];
  qs.forEach((value, key) => params.push({ key, value }));
  return { path, params };
}

function buildPathWithQuery(path: string, params: KeyValuePair[]): string {
  const clean = params.filter((p) => p.key.trim().length > 0);
  if (clean.length === 0) return path;
  const qs = new URLSearchParams();
  for (const p of clean) qs.append(p.key.trim(), p.value);
  return `${path}?${qs.toString()}`;
}

export function InspectorPage({
  entries,
  tunnels = [],
  stats,
  pausedScopes,
  aiConfig,
  embedded = false,
  initialScopeFilter,
  initialEntryId,
  onOpenTunnelDetail,
  onRefresh,
  onSaveGeneratedDecoder,
}: InspectorPageProps) {
  const [selectedId, setSelectedId] = useState<string | null>(
    initialEntryId ?? entries[0]?.id ?? null,
  );
  const [scopeFilter, setScopeFilter] = useState(initialScopeFilter ?? "ALL");
  const [resourceMode, setResourceMode] = useState<ResourceMode>("all");
  const [methodFilter, setMethodFilter] = useState("ALL");
  const [statusFilter, setStatusFilter] = useState("ALL");
  const [search, setSearch] = useState("");
  const [headerQuery, setHeaderQuery] = useState("");
  const [replaying, setReplaying] = useState(false);

  // Edit & Replay modal
  const [editOpen, setEditOpen] = useState(false);
  const [editMethod, setEditMethod] = useState("POST");
  const [editPath, setEditPath] = useState("/");
  const [editQueryParams, setEditQueryParams] = useState<KeyValuePair[]>([]);
  const [editTarget, setEditTarget] = useState("");
  const [editHeaders, setEditHeaders] = useState<KeyValuePair[]>([]);
  const [editBody, setEditBody] = useState("");

  // Diff modal
  const [diffOpen, setDiffOpen] = useState(false);
  const [diffLeftId, setDiffLeftId] = useState("");
  const [diffRightId, setDiffRightId] = useState("");
  const [diffOnlyChanges, setDiffOnlyChanges] = useState(true);
  const [diffResult, setDiffResult] = useState<EntryDiffResult | null>(null);

  // BYOK AI Copilot output
  const [aiBusy, setAiBusy] = useState(false);
  const [aiOutput, setAiOutput] = useState<string | null>(null);
  const [aiOutputTitle, setAiOutputTitle] = useState("AI Copilot Analysis");

  const listParentRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (initialScopeFilter) setScopeFilter(initialScopeFilter);
  }, [initialScopeFilter]);

  useEffect(() => {
    if (initialEntryId) setSelectedId(initialEntryId);
  }, [initialEntryId]);

  const scopePills = useMemo(() => {
    const counts = new Map<string, number>();
    for (const e of entries) {
      if (e.scope_key) counts.set(e.scope_key, (counts.get(e.scope_key) ?? 0) + 1);
    }
    return Array.from(counts.entries())
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([scopeKey, count]) => ({ id: scopeKey, label: scopeKey, count }));
  }, [entries]);

  const activeTunnelForScope = useMemo(
    () =>
      scopeFilter !== "ALL"
        ? tunnels.find((t) => t.scope_key === scopeFilter) ?? null
        : null,
    [tunnels, scopeFilter],
  );

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return entries.filter((e) => {
      if (scopeFilter !== "ALL" && e.scope_key !== scopeFilter) return false;
      if (resourceMode !== "all" && classifyResource(e) !== resourceMode) return false;
      if (methodFilter !== "ALL" && e.method !== methodFilter) return false;
      if (statusFilter === "2xx" && !(e.status >= 200 && e.status < 300)) return false;
      if (statusFilter === "3xx" && !(e.status >= 300 && e.status < 400)) return false;
      if (statusFilter === "4xx" && !(e.status >= 400 && e.status < 500)) return false;
      if (statusFilter === "5xx" && e.status < 500) return false;
      if (!q) return true;
      return `${e.method} ${e.path} ${e.status} ${e.scope_key} ${e.decoded_webhook?.provider ?? ""} ${e.decoded_webhook?.event_type ?? ""}`
        .toLowerCase()
        .includes(q);
    });
  }, [entries, scopeFilter, resourceMode, methodFilter, statusFilter, search]);

  const rowVirtualizer = useVirtualizer({
    count: filtered.length,
    getScrollElement: () => listParentRef.current,
    estimateSize: () => 58,
    overscan: 12,
  });

  const selected = useMemo(
    () =>
      filtered.find((e) => e.id === selectedId) ??
      entries.find((e) => e.id === selectedId) ??
      filtered[0] ??
      null,
    [filtered, entries, selectedId],
  );

  const activeScopeKey = scopeFilter === "ALL" ? "*" : scopeFilter;
  const capturePaused =
    pausedScopes.includes("*") || pausedScopes.includes(activeScopeKey);

  const handleToggleCapture = async () => {
    try {
      await ipc.setCapturePaused(activeScopeKey, !capturePaused);
      onRefresh();
    } catch (err) {
      toast.error((err as Error).message || String(err));
    }
  };

  const handleReplay = async (entry: CapturedExchange) => {
    setReplaying(true);
    try {
      const next = await ipc.replayInspectorEntry(entry.id);
      toast.success(`Replayed → HTTP ${next.status}`);
      setSelectedId(next.id);
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setReplaying(false);
    }
  };

  const openEditReplay = (entry: CapturedExchange) => {
    const split = splitPathAndQuery(entry.path);
    setEditMethod(entry.method);
    setEditPath(split.path);
    setEditQueryParams(split.params);
    setEditTarget("");
    setEditHeaders(entry.request_headers.map(([key, value]) => ({ key, value })));
    setEditBody(decodeUtf8Bytes(entry.request_body));
    setEditOpen(true);
  };

  const submitEditReplay = async () => {
    if (!selected) return;
    setReplaying(true);
    try {
      const finalPath = buildPathWithQuery(editPath.trim() || "/", editQueryParams);
      const res = await ipc.replayInspectorModified({
        parent_entry_id: selected.id,
        target_base_url: editTarget.trim(),
        method: editMethod,
        path: finalPath,
        headers: editHeaders.filter((h) => h.key.trim()).map((h) => [h.key, h.value]),
        body: encodeUtf8Bytes(editBody),
      });
      toast.success(`Modified replay → HTTP ${res.status}`);
      setEditOpen(false);
      setSelectedId(res.id);
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setReplaying(false);
    }
  };

  const handleExport = async (entryId: string, format: string, label: string) => {
    try {
      const res = await ipc.exportInspectorEntry(entryId, format);
      await writeClipboardText(res.body);
      toast.success(`Copied ${label} to clipboard`);
    } catch (err) {
      toast.error((err as Error).message || String(err));
    }
  };

  const openDiffModal = (entry: CapturedExchange) => {
    const other = entries.find((e) => e.id !== entry.id)?.id ?? entry.id;
    setDiffLeftId(entry.id);
    setDiffRightId(other);
    setDiffResult(null);
    setDiffOpen(true);
    void ipc
      .diffInspectorEntries(entry.id, other)
      .then(setDiffResult)
      .catch((err) => toast.error(String(err)));
  };

  const runDiff = async (l: string, r: string) => {
    setDiffLeftId(l);
    setDiffRightId(r);
    if (!l || !r) return;
    try {
      setDiffResult(await ipc.diffInspectorEntries(l, r));
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleAiExplain = async (entry: CapturedExchange) => {
    setAiBusy(true);
    setAiOutputTitle(`AI Explanation — ${entry.method} ${entry.path}`);
    setAiOutput(null);
    try {
      const text = await ipc.aiExplainEntry(entry.id);
      setAiOutput(text);
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setAiBusy(false);
    }
  };

  const handleAiDecoder = async (entry: CapturedExchange) => {
    setAiBusy(true);
    setAiOutputTitle(`Generated Decoder TOML — ${entry.path}`);
    setAiOutput(null);
    try {
      const toml = await ipc.aiGenerateDecoder(entry.id);
      setAiOutput(toml);
      onSaveGeneratedDecoder?.(toml);
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setAiBusy(false);
    }
  };

  const reqBody = selected ? decodeUtf8Bytes(selected.request_body) : "";
  const respBody = selected ? decodeUtf8Bytes(selected.response_body) : "";
  const reqPretty = useMemo(() => tryPrettyJson(reqBody), [reqBody]);
  const respPretty = useMemo(() => tryPrettyJson(respBody), [respBody]);

  const reqLang = useMemo(
    () =>
      detectCodeLanguage(
        reqPretty.formatted,
        selected ? findHeader(selected.request_headers, "content-type") : undefined,
      ),
    [reqPretty.formatted, selected],
  );
  const respLang = useMemo(
    () =>
      detectCodeLanguage(
        respPretty.formatted,
        selected ? findHeader(selected.response_headers, "content-type") : undefined,
      ),
    [respPretty.formatted, selected],
  );

  const filterHeaders = (list: Array<[string, string]>) => {
    const needle = headerQuery.trim().toLowerCase();
    if (!needle) return list;
    return list.filter(
      ([k, v]) => k.toLowerCase().includes(needle) || v.toLowerCase().includes(needle),
    );
  };

  const visibleDiffLines = useMemo(
    () =>
      (diffResult?.response_body_lines ?? []).filter(
        (line) => !diffOnlyChanges || line.kind !== "unchanged",
      ),
    [diffResult, diffOnlyChanges],
  );

  const visibleDiffHeaders = useMemo(
    () =>
      (diffResult?.response_headers ?? []).filter(
        (h) => !diffOnlyChanges || h.kind !== "unchanged",
      ),
    [diffResult, diffOnlyChanges],
  );

  return (
    <div
      className={
        embedded
          ? "flex h-full min-h-0 flex-col gap-3"
          : "flex h-[calc(100dvh-100px)] min-h-[520px] flex-col gap-3.5"
      }
    >
      {!embedded && (
        <PageHeader
          title="Inspector"
          description={
            stats
              ? `${stats.total_entries} captured · ${stats.errors_4xx} 4xx · ${stats.errors_5xx} 5xx · ${stats.ws_entries} WS · ${stats.sse_entries} SSE · avg ${formatDuration(stats.avg_duration_ms)}`
              : "Inspect live HTTP, WebSocket, and SSE traffic across all active tunnels."
          }
          actions={
            <div className="flex items-center gap-2">
              <Button size="sm" variant="outline" onClick={() => void handleToggleCapture()}>
                {capturePaused ? (
                  <>
                    <PlayIcon className="size-3.5" />
                    Resume Capture
                  </>
                ) : (
                  <>
                    <PauseIcon className="size-3.5" />
                    Pause Capture
                  </>
                )}
              </Button>
              <Button
                size="sm"
                variant="outline"
                disabled={entries.length === 0}
                onClick={() =>
                  void ipc
                    .clearInspectorEntries(scopeFilter === "ALL" ? null : scopeFilter)
                    .then(() => {
                      setSelectedId(null);
                      onRefresh();
                    })
                }
              >
                <TrashIcon className="size-3.5" />
                Clear ({filtered.length})
              </Button>
            </div>
          }
        />
      )}

      {embedded && capturePaused && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-warning/35 bg-warning/10 px-3.5 py-2 text-xs">
          <div className="flex items-center gap-2 text-warning">
            <PauseIcon className="size-3.5 shrink-0" />
            <span>
              Traffic capture is paused for <strong>{scopeFilter}</strong>. Requests still forward
              normally.
            </span>
          </div>
          <Button size="xs" variant="outline" onClick={() => void handleToggleCapture()}>
            <PlayIcon className="size-3" />
            Resume
          </Button>
        </div>
      )}

      {/* DevTools-Grade Filter Toolbar */}
      <div className="space-y-2 rounded-2xl border border-border/50 bg-card p-3">
        {!embedded && scopePills.length > 0 && (
          <div className="flex min-w-0 items-center gap-2 border-b border-border/50 pb-2">
            <span className="shrink-0 text-[10px] font-semibold tracking-wider text-muted-foreground uppercase">
              Scope
            </span>
            <FilterGroup
              className="flex-1"
              ariaLabel="Filter traffic by tunnel scope"
              value={scopeFilter}
              onValueChange={setScopeFilter}
              items={[
                { id: "ALL", label: "All Tunnels", count: entries.length },
                ...scopePills,
              ]}
            />
            {activeTunnelForScope && onOpenTunnelDetail && (
              <Button
                size="xs"
                variant="ghost"
                className="shrink-0 text-brand-accent-foreground dark:text-brand-accent"
                onClick={() => onOpenTunnelDetail(activeTunnelForScope.id)}
              >
                Open {activeTunnelForScope.name} Workspace
                <ArrowUpRightIcon className="size-3.5" />
              </Button>
            )}
          </div>
        )}

        {/* Search + Method/Status selects */}
        <div className="flex flex-wrap items-center gap-2">
          <div className="relative min-w-[200px] flex-1">
            <MagnifyingGlassIcon className="pointer-events-none absolute top-1/2 left-3 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Search path, webhook provider, event, status…"
              className="h-8 w-full rounded-xl border border-input bg-background/80 pr-8 pl-8 text-xs text-foreground placeholder:text-muted-foreground focus:border-ring focus:outline-none"
            />
            {search && (
              <button
                type="button"
                aria-label="Clear search"
                onClick={() => setSearch("")}
                className="absolute top-1/2 right-2.5 -translate-y-1/2 text-muted-foreground hover:text-foreground"
              >
                <XIcon className="size-3.5" />
              </button>
            )}
          </div>
          <div className="w-32">
            <SelectInput
              value={methodFilter}
              onChange={setMethodFilter}
              options={["ALL", "GET", "POST", "PUT", "PATCH", "DELETE"].map((m) => ({
                value: m,
                label: m === "ALL" ? "All Methods" : m,
              }))}
            />
          </div>
          <div className="w-32">
            <SelectInput
              value={statusFilter}
              onChange={setStatusFilter}
              options={[
                { value: "ALL", label: "All Status" },
                { value: "2xx", label: "2xx OK" },
                { value: "3xx", label: "3xx Redirect" },
                { value: "4xx", label: "4xx Client" },
                { value: "5xx", label: "5xx Server" },
              ]}
            />
          </div>
        </div>

        {/* Chrome DevTools Resource Type Strip */}
        <div className="flex items-center gap-2 border-t border-border/50 pt-2">
          <FilterGroup
            className="flex-1"
            ariaLabel="Filter by resource type"
            value={resourceMode}
            onValueChange={(v) => setResourceMode(v as ResourceMode)}
            items={RESOURCE_MODES}
          />
          <span className="shrink-0 font-mono text-[11px] text-muted-foreground tabular-nums">
            {filtered.length} / {entries.length}
          </span>
        </div>
      </div>

      {/* Main Split View: Virtualized List + Syntax-Highlighted Detail */}
      <div className="grid min-h-0 flex-1 grid-cols-1 gap-3.5 lg:grid-cols-[360px_1fr]">
        {/* Virtualized Request List */}
        <div className="flex min-h-0 flex-col overflow-hidden rounded-2xl border border-border/50 bg-card">
          {filtered.length === 0 ? (
            <div className="flex flex-1 items-center justify-center p-6">
              <EmptyState
                title={entries.length === 0 ? "Waiting for traffic" : "No matching requests"}
                description={
                  entries.length === 0
                    ? "HTTP, WebSocket, and SSE requests appear live from telporad."
                    : "Adjust your scope, resource type, or search filters."
                }
              />
            </div>
          ) : (
            <div ref={listParentRef} className="min-h-0 flex-1 overflow-y-auto">
              <div
                style={{
                  height: `${rowVirtualizer.getTotalSize()}px`,
                  width: "100%",
                  position: "relative",
                }}
              >
                {rowVirtualizer.getVirtualItems().map((vRow) => {
                  const entry = filtered[vRow.index];
                  const isSelected = selected?.id === entry.id;
                  return (
                    <button
                      key={entry.id}
                      type="button"
                      onClick={() => {
                        setSelectedId(entry.id);
                        setAiOutput(null);
                      }}
                      style={{
                        position: "absolute",
                        top: 0,
                        left: 0,
                        width: "100%",
                        height: `${vRow.size}px`,
                        transform: `translateY(${vRow.start}px)`,
                      }}
                      className={`flex flex-col justify-center gap-1 border-b border-border/50 px-3.5 text-left transition-colors ${
                        isSelected ? "bg-brand-accent-soft" : "hover:bg-foreground/[0.035]"
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-1.5 font-mono text-xs">
                          <Badge variant="outline" className="px-1.5 py-0 text-[10px]">
                            {entry.method}
                          </Badge>
                          {entry.kind !== "http" && (
                            <Badge variant="secondary" className="px-1 py-0 text-[9px] uppercase">
                              {entry.kind === "web_socket" ? "WS" : "SSE"}
                            </Badge>
                          )}
                          {entry.mocked && (
                            <Badge variant="secondary" className="px-1 py-0 text-[9px]">
                              MOCK
                            </Badge>
                          )}
                          <span className="truncate font-medium text-foreground">
                            {entry.path}
                          </span>
                        </div>
                        <StatusBadge
                          status={
                            entry.status >= 500
                              ? "error"
                              : entry.status >= 400
                                ? "warning"
                                : "active"
                          }
                          label={String(entry.status || "—")}
                        />
                      </div>
                      <div className="flex items-center justify-between gap-2 text-[11px] text-muted-foreground">
                        <div className="flex min-w-0 items-center gap-1.5 truncate">
                          {entry.decoded_webhook && (
                            <span className="truncate rounded bg-brand-accent-soft px-1.5 py-0 text-[10px] font-medium text-foreground dark:text-brand-accent">
                              {entry.decoded_webhook.provider}
                              {entry.decoded_webhook.event_type
                                ? ` · ${entry.decoded_webhook.event_type}`
                                : ""}
                            </span>
                          )}
                        </div>
                        <span className="shrink-0 font-mono text-[10px] tabular-nums">
                          {formatDuration(entry.duration_ms)} · {formatUnixMs(entry.timestamp_unix_ms)}
                        </span>
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>
          )}
        </div>

        {/* Right Detail Panel */}
        <div className="flex min-h-0 flex-col overflow-hidden rounded-2xl border border-border/50 bg-card">
          {!selected ? (
            <div className="flex flex-1 items-center justify-center p-6">
              <EmptyState
                title="Select a request to inspect"
                description="View syntax-highlighted payloads, searchable headers, WS frames, AI SSE streams, diff responses, and export in 7 formats."
              />
            </div>
          ) : (
            <>
              <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border/60 px-4 py-3">
                <div className="min-w-0">
                  <div className="flex items-center gap-2 font-mono text-sm font-semibold">
                    <Badge variant="outline">{selected.method}</Badge>
                    <span className="truncate selectable">{selected.path}</span>
                  </div>
                  <p className="mt-0.5 font-mono text-[11px] text-muted-foreground tabular-nums">
                    HTTP {selected.status} · {formatDuration(selected.duration_ms)} ·{" "}
                    {selected.scope_key}
                  </p>
                </div>

                <div className="flex flex-wrap items-center gap-1.5">
                  <DropdownMenu>
                    <DropdownMenuTrigger
                      render={
                        <Button size="sm" variant="outline">
                          <CopyIcon className="size-3.5" />
                          Export
                        </Button>
                      }
                    />
                    <DropdownMenuContent align="end">
                      {EXPORT_FORMATS.map((f) => (
                        <DropdownMenuItem
                          key={f.id}
                          onClick={() => void handleExport(selected.id, f.id, f.label)}
                        >
                          {f.label}
                        </DropdownMenuItem>
                      ))}
                    </DropdownMenuContent>
                  </DropdownMenu>

                  <Button
                    size="sm"
                    variant="outline"
                    disabled={entries.length < 2}
                    onClick={() => openDiffModal(selected)}
                  >
                    <ArrowsLeftRightIcon className="size-3.5" />
                    Diff
                  </Button>

                  <Button size="sm" variant="outline" onClick={() => openEditReplay(selected)}>
                    <PencilSimpleIcon className="size-3.5" />
                    Edit
                  </Button>

                  <Button
                    size="sm"
                    disabled={replaying}
                    onClick={() => void handleReplay(selected)}
                  >
                    <ArrowCounterClockwiseIcon className="size-3.5" />
                    Replay
                  </Button>

                  {aiConfig?.enabled && (
                    <DropdownMenu>
                      <DropdownMenuTrigger
                        render={
                          <Button size="sm" variant="secondary" disabled={aiBusy}>
                            <SparkleIcon className="size-3.5" />
                            {aiBusy ? "Thinking…" : "AI"}
                          </Button>
                        }
                      />
                      <DropdownMenuContent align="end">
                        <DropdownMenuItem onClick={() => void handleAiExplain(selected)}>
                          Explain request / error (redacted)
                        </DropdownMenuItem>
                        <DropdownMenuItem onClick={() => void handleAiDecoder(selected)}>
                          Generate custom decoder TOML
                        </DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  )}
                </div>
              </div>

              <div className="min-h-0 flex-1 space-y-4 overflow-y-auto p-4">
                {aiOutput && (
                  <AlertBanner
                    variant="info"
                    title={aiOutputTitle}
                    description={
                      <pre className="mt-2 max-h-60 overflow-auto whitespace-pre-wrap font-mono text-xs selectable">
                        {aiOutput}
                      </pre>
                    }
                    action={<CopyButton value={aiOutput} />}
                  />
                )}

                {selected.decoded_webhook && (
                  <AlertBanner
                    variant="success"
                    title={`${selected.decoded_webhook.display_name} (${selected.decoded_webhook.category})`}
                    description={[
                      selected.decoded_webhook.event_type
                        ? `Event: ${selected.decoded_webhook.event_type}`
                        : null,
                      selected.decoded_webhook.delivery_id
                        ? `Delivery: ${selected.decoded_webhook.delivery_id}`
                        : null,
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                  />
                )}

                <Tabs defaultValue={selected.kind === "sse" ? "sse" : "request"}>
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <TabsList>
                      <TabsTrigger value="request">
                        Request ({formatBytes(selected.request_body.length)})
                      </TabsTrigger>
                      <TabsTrigger value="response">
                        Response ({formatBytes(selected.response_body.length)})
                      </TabsTrigger>
                      {(selected.kind === "web_socket" || selected.ws_frames.length > 0) && (
                        <TabsTrigger value="ws">
                          WS Frames ({selected.ws_frames.length})
                        </TabsTrigger>
                      )}
                      {(selected.kind === "sse" || selected.sse_events.length > 0) && (
                        <TabsTrigger value="sse">
                          SSE / AI Stream ({selected.sse_events.length})
                        </TabsTrigger>
                      )}
                    </TabsList>

                    <div className="relative w-48">
                      <MagnifyingGlassIcon className="pointer-events-none absolute top-1/2 left-2.5 size-3 -translate-y-1/2 text-muted-foreground" />
                      <input
                        type="text"
                        value={headerQuery}
                        onChange={(e) => setHeaderQuery(e.target.value)}
                        placeholder="Filter headers…"
                        className="h-7 w-full rounded-lg border border-input bg-background/80 pr-2.5 pl-7 text-[11px] text-foreground placeholder:text-muted-foreground focus:border-ring focus:outline-none"
                      />
                    </div>
                  </div>

                  <TabsContent value="request" className="mt-3 space-y-3">
                    <div className="overflow-hidden rounded-xl border border-border/60 bg-background/50">
                      {filterHeaders(selected.request_headers).map(([k, v], i) => (
                        <div
                          key={`${k}-${i}`}
                          className="grid grid-cols-[180px_1fr] gap-2 border-b border-border/50 px-3 py-1.5 font-mono text-xs last:border-b-0"
                        >
                          <span className="text-muted-foreground">{k}</span>
                          <span className="break-all text-foreground selectable">{v}</span>
                        </div>
                      ))}
                    </div>
                    <div className="space-y-1.5">
                      <div className="flex items-center justify-between">
                        <span className="text-xs font-medium text-muted-foreground">
                          Request Body ({formatBytes(selected.request_body.length)})
                        </span>
                        {reqBody && <CopyButton value={reqPretty.formatted} />}
                      </div>
                      <CodeInput
                        readOnly
                        value={reqPretty.formatted || "(empty body)"}
                        language={reqLang}
                        minHeight="120px"
                        maxHeight="360px"
                      />
                    </div>
                  </TabsContent>

                  <TabsContent value="response" className="mt-3 space-y-3">
                    <div className="overflow-hidden rounded-xl border border-border/60 bg-background/50">
                      {filterHeaders(selected.response_headers).map(([k, v], i) => (
                        <div
                          key={`${k}-${i}`}
                          className="grid grid-cols-[180px_1fr] gap-2 border-b border-border/50 px-3 py-1.5 font-mono text-xs last:border-b-0"
                        >
                          <span className="text-muted-foreground">{k}</span>
                          <span className="break-all text-foreground selectable">{v}</span>
                        </div>
                      ))}
                    </div>
                    <div className="space-y-1.5">
                      <div className="flex items-center justify-between">
                        <span className="text-xs font-medium text-muted-foreground">
                          Response Body ({formatBytes(selected.response_body.length)})
                        </span>
                        {respBody && <CopyButton value={respPretty.formatted} />}
                      </div>
                      <CodeInput
                        readOnly
                        value={respPretty.formatted || "(empty body)"}
                        language={respLang}
                        minHeight="140px"
                        maxHeight="400px"
                      />
                    </div>
                  </TabsContent>

                  <TabsContent value="ws" className="mt-3 space-y-2">
                    {selected.ws_frames.map((frame) => (
                      <div
                        key={frame.seq}
                        className="rounded-xl border border-border/60 bg-background/60 p-3 font-mono text-xs"
                      >
                        <div className="mb-1 flex items-center justify-between text-[11px] text-muted-foreground">
                          <span>
                            #{frame.seq} ·{" "}
                            {frame.direction === "client_to_server" ? "C → S" : "S → C"} ·{" "}
                            {frame.opcode}
                          </span>
                          <span>{formatBytes(frame.size_bytes)}</span>
                        </div>
                        <pre className="overflow-auto whitespace-pre-wrap text-foreground selectable">
                          {frame.payload_preview}
                        </pre>
                      </div>
                    ))}
                  </TabsContent>

                  <TabsContent value="sse" className="mt-3">
                    <AiStreamViewer events={selected.sse_events} />
                  </TabsContent>
                </Tabs>
              </div>
            </>
          )}
        </div>
      </div>

      {/* Edit & Replay Modal (with Query Params + CodeMirror 6) */}
      <Modal
        open={editOpen}
        onOpenChange={setEditOpen}
        size="lg"
        title="Edit & Replay Request"
        description="Modify method, path, query parameters, headers, or body and replay directly to localhost."
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="outline" onClick={() => setEditOpen(false)}>
              Cancel
            </Button>
            <Button disabled={replaying} onClick={() => void submitEditReplay()}>
              Send Replay
            </Button>
          </div>
        }
      >
        <div className="max-h-[65vh] space-y-3 overflow-y-auto pr-1">
          <div className="grid grid-cols-[120px_1fr] gap-2">
            <SelectInput
              label="Method"
              value={editMethod}
              onChange={setEditMethod}
              options={["GET", "POST", "PUT", "PATCH", "DELETE"].map((m) => ({
                value: m,
                label: m,
              }))}
            />
            <TextInput label="Path" value={editPath} onChange={setEditPath} />
          </div>
          <KeyValueInput
            label="Query Parameters"
            optional
            value={editQueryParams}
            onChange={setEditQueryParams}
            keyPlaceholder="param"
            valuePlaceholder="value"
            addLabel="Add query param"
          />
          <TextInput
            label="Target Base URL (optional)"
            value={editTarget}
            onChange={setEditTarget}
            placeholder="http://127.0.0.1:3000"
          />
          <KeyValueInput
            label="Headers"
            value={editHeaders}
            onChange={setEditHeaders}
            keyPlaceholder="Header"
            valuePlaceholder="Value"
          />
          <CodeInput
            label="Request Body"
            value={editBody}
            onChange={setEditBody}
            language="json"
            minHeight="140px"
          />
        </div>
      </Modal>

      {/* Response Diff Modal (with "Only changes" toggle) */}
      <Modal
        open={diffOpen}
        onOpenChange={setDiffOpen}
        size="xl"
        title="Compare Captured Exchanges"
        description="Inspect header deltas and unified line-by-line response body diff."
      >
        <div className="space-y-4">
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <SelectInput
              label="Baseline (Left)"
              value={diffLeftId}
              onChange={(v) => void runDiff(v, diffRightId)}
              options={entries.slice(0, 40).map((e) => ({
                value: e.id,
                label: `${e.method} ${e.path} [${e.status}]`,
              }))}
            />
            <SelectInput
              label="Comparison (Right)"
              value={diffRightId}
              onChange={(v) => void runDiff(diffLeftId, v)}
              options={entries.slice(0, 40).map((e) => ({
                value: e.id,
                label: `${e.method} ${e.path} [${e.status}]`,
              }))}
            />
          </div>

          <SwitchInput
            label="Only show changed headers & lines"
            checked={diffOnlyChanges}
            onChange={setDiffOnlyChanges}
          />

          {diffResult && (
            <div className="space-y-3">
              <div className="flex items-center gap-3 font-mono text-xs">
                <span>
                  Status: {diffResult.left_status} → {diffResult.right_status}
                </span>
                <span>
                  Latency delta: {diffResult.duration_delta_ms >= 0 ? "+" : ""}
                  {diffResult.duration_delta_ms}ms
                </span>
              </div>

              {visibleDiffHeaders.length > 0 && (
                <div className="overflow-hidden rounded-xl border border-border/60 bg-background/50 font-mono text-xs">
                  {visibleDiffHeaders.map((h) => (
                    <div
                      key={h.name}
                      className="grid grid-cols-[160px_1fr_1fr] gap-2 border-b border-border/50 px-3 py-1.5 last:border-b-0"
                    >
                      <span className="text-muted-foreground">{h.name}</span>
                      <span className="truncate text-destructive">{h.left ?? "—"}</span>
                      <span className="truncate text-success">{h.right ?? "—"}</span>
                    </div>
                  ))}
                </div>
              )}

              <pre className="max-h-80 overflow-auto rounded-xl border border-border bg-background p-3 font-mono text-xs selectable">
                {visibleDiffLines.length === 0 ? (
                  <span className="text-muted-foreground">Response bodies are identical.</span>
                ) : (
                  visibleDiffLines.map((line, i) => (
                    <div
                      key={i}
                      className={
                        line.kind === "added"
                          ? "bg-success/12 text-success"
                          : line.kind === "removed"
                            ? "bg-destructive/12 text-destructive"
                            : "text-muted-foreground"
                      }
                    >
                      {line.kind === "added" ? "+ " : line.kind === "removed" ? "- " : "  "}
                      {line.text}
                    </div>
                  ))
                )}
              </pre>
            </div>
          )}
        </div>
      </Modal>
    </div>
  );
}
