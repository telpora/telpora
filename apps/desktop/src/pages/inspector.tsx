import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowCounterClockwiseIcon,
  ArrowUpRightIcon,
  ArrowsLeftRightIcon,
  CaretUpDownIcon,
  CheckIcon,
  CopyIcon,
  PauseIcon,
  PencilSimpleIcon,
  PlayIcon,
  PlugsConnectedIcon,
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
  FeatureIllustration,
  KeyValueInput,
  MasterDetailLayout,
  MethodBadge,
  Modal,
  PageHeader,
  ProtocolBadge,
  SearchInput,
  SelectInput,
  StatusDot,
  Switch,
  TextInput,
  UnderlineTabs,
  cn,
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
  onRefreshRules?: () => void;
  onSaveGeneratedDecoder?: (toml: string) => void;
}

type ResourceGroup =
  | "all"
  | "api"
  | "webhooks"
  | "streams"
  | "pages"
  | "assets"
  | "other";

const RESOURCE_GROUPS: Array<{ id: ResourceGroup; label: string }> = [
  { id: "all", label: "All" },
  { id: "api", label: "API / XHR" },
  { id: "webhooks", label: "Webhooks" },
  { id: "streams", label: "Streams" },
  { id: "pages", label: "Pages" },
  { id: "assets", label: "Assets" },
  { id: "other", label: "Other" },
];

const EXPORT_FORMATS = [
  { id: "curl", label: "cURL" },
  { id: "httpie", label: "HTTPie" },
  { id: "fetch", label: "JavaScript fetch()" },
  { id: "har", label: "HAR 1.2 (JSON)" },
  { id: "pest", label: "Laravel Pest test" },
  { id: "reqwest", label: "Rust reqwest" },
  { id: "ai_markdown", label: "Copy for AI (secrets removed)" },
];

function findHeader(headers: Array<[string, string]>, name: string): string {
  const lower = name.toLowerCase();
  for (const [k, v] of headers) {
    if (k.toLowerCase() === lower) return v;
  }
  return "";
}

function classifyResourceGroup(entry: CapturedExchange): Exclude<ResourceGroup, "all"> {
  if (entry.decoded_webhook) return "webhooks";
  if (entry.kind === "web_socket" || entry.kind === "sse") return "streams";

  const ct = findHeader(entry.response_headers, "content-type").toLowerCase();
  if (ct.includes("application/json") || ct.includes("application/graphql") || ct.includes("application/xml")) {
    return "api";
  }
  if (ct.includes("text/html")) return "pages";
  if (
    ct.includes("javascript") ||
    ct.includes("ecmascript") ||
    ct.includes("text/css") ||
    ct.startsWith("image/") ||
    ct.startsWith("audio/") ||
    ct.startsWith("video/") ||
    ct.startsWith("font/") ||
    ct.includes("woff")
  ) {
    return "assets";
  }

  const path = entry.path.split("?")[0].toLowerCase();
  if (
    path.endsWith(".js") ||
    path.endsWith(".mjs") ||
    path.endsWith(".ts") ||
    path.endsWith(".css") ||
    /\.(png|jpe?g|gif|svg|webp|ico|woff2?|ttf|otf|eot|mp4|webm|mp3|wav)$/.test(path)
  ) {
    return "assets";
  }
  if (path.startsWith("/api/") || path.startsWith("/graphql") || path.startsWith("/trpc")) {
    return "api";
  }
  if (path.includes("webhook") || path.includes("/hooks/")) {
    return "webhooks";
  }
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
  onRefreshRules,
  onSaveGeneratedDecoder,
}: InspectorPageProps) {
  const [selectedId, setSelectedId] = useState<string | null>(
    initialEntryId ?? entries[0]?.id ?? null,
  );
  const [detailTab, setDetailTab] = useState<"request" | "response" | "ws" | "sse">("request");
  const [scopeFilter, setScopeFilter] = useState(initialScopeFilter ?? "ALL");
  const [scopeModalOpen, setScopeModalOpen] = useState(false);
  const [scopeSearch, setScopeSearch] = useState("");
  const [resourceGroup, setResourceGroup] = useState<ResourceGroup>("all");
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

  const scopeLabelMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const t of tunnels) {
      if (t.scope_key) {
        const cleanHost = t.public_urls[0]?.replace(/^https?:\/\//, "");
        map.set(t.scope_key, t.name || cleanHost || t.local_target);
      }
    }
    for (const e of entries) {
      if (!e.scope_key || map.has(e.scope_key)) continue;
      const host = findHeader(e.request_headers, "host").trim();
      if (host) {
        map.set(e.scope_key, host);
      }
    }
    return map;
  }, [tunnels, entries]);

  const formatScopeLabel = useCallback(
    (scopeKey?: string | null): string => {
      if (!scopeKey) return "Tunnel";
      const resolved = scopeLabelMap.get(scopeKey);
      if (resolved) return resolved;
      const tunMatch = scopeKey.match(/tun_([a-z0-9]{4})/i);
      if (tunMatch) return `Past tunnel · ${tunMatch[1]}`;
      return scopeKey.length > 24 ? `${scopeKey.slice(0, 20)}…` : scopeKey;
    },
    [scopeLabelMap],
  );

  const scopeDirectory = useMemo(() => {
    const tunnelByScope = new Map<string, ManagedTunnel>();
    for (const t of tunnels) {
      if (t.scope_key) tunnelByScope.set(t.scope_key, t);
    }

    const statsByScope = new Map<
      string,
      {
        count: number;
        errors: number;
        lastSeenMs: number;
        host: string;
        sampleReq: string;
      }
    >();

    for (const e of entries) {
      if (!e.scope_key) continue;
      const existing = statsByScope.get(e.scope_key);
      const isErr = e.status >= 400;
      const host = findHeader(e.request_headers, "host").trim();
      const sampleReq = `${e.method} ${e.path}`;
      if (!existing) {
        statsByScope.set(e.scope_key, {
          count: 1,
          errors: isErr ? 1 : 0,
          lastSeenMs: e.timestamp_unix_ms,
          host,
          sampleReq,
        });
      } else {
        existing.count += 1;
        if (isErr) existing.errors += 1;
        if (e.timestamp_unix_ms > existing.lastSeenMs) {
          existing.lastSeenMs = e.timestamp_unix_ms;
          existing.sampleReq = sampleReq;
        }
        if (!existing.host && host) existing.host = host;
      }
    }

    const allKeys = new Set<string>([...tunnelByScope.keys(), ...statsByScope.keys()]);

    const active: Array<{
      scopeKey: string;
      tunnel: ManagedTunnel;
      label: string;
      publicHost: string;
      localTarget: string;
      count: number;
      errors: number;
      lastSeenMs: number;
    }> = [];

    const stopped: Array<{
      scopeKey: string;
      label: string;
      sampleReq: string;
      count: number;
      errors: number;
      lastSeenMs: number;
    }> = [];

    for (const scopeKey of allKeys) {
      const tunnel = tunnelByScope.get(scopeKey);
      const st = statsByScope.get(scopeKey);
      if (tunnel) {
        const publicHost = tunnel.public_urls[0]?.replace(/^https?:\/\//, "") ?? "";
        active.push({
          scopeKey,
          tunnel,
          label: tunnel.name || publicHost || tunnel.local_target,
          publicHost,
          localTarget: tunnel.local_target,
          count: st?.count ?? 0,
          errors: st?.errors ?? 0,
          lastSeenMs: st?.lastSeenMs ?? tunnel.started_at_unix_ms,
        });
      } else if (st) {
        const tunMatch = scopeKey.match(/tun_([a-z0-9]{4})/i);
        const fallbackLabel = tunMatch ? `Past tunnel · ${tunMatch[1]}` : "Past tunnel";
        stopped.push({
          scopeKey,
          label: st.host || fallbackLabel,
          sampleReq: st.sampleReq,
          count: st.count,
          errors: st.errors,
          lastSeenMs: st.lastSeenMs,
        });
      }
    }

    active.sort((a, b) => b.count - a.count || a.label.localeCompare(b.label));
    stopped.sort((a, b) => b.lastSeenMs - a.lastSeenMs);

    return { active, stopped, totalScopes: active.length + stopped.length };
  }, [tunnels, entries]);

  const filteredScopeDirectory = useMemo(() => {
    const q = scopeSearch.trim().toLowerCase();
    if (!q) return scopeDirectory;
    return {
      active: scopeDirectory.active.filter(
        (item) =>
          item.label.toLowerCase().includes(q) ||
          item.publicHost.toLowerCase().includes(q) ||
          item.localTarget.toLowerCase().includes(q),
      ),
      stopped: scopeDirectory.stopped.filter(
        (item) =>
          item.label.toLowerCase().includes(q) ||
          item.sampleReq.toLowerCase().includes(q),
      ),
      totalScopes: scopeDirectory.totalScopes,
    };
  }, [scopeDirectory, scopeSearch]);

  const activeTunnelForScope = useMemo(
    () =>
      scopeFilter !== "ALL"
        ? tunnels.find((t) => t.scope_key === scopeFilter) ?? null
        : null,
    [tunnels, scopeFilter],
  );

  const scopedEntries = useMemo(
    () =>
      scopeFilter === "ALL" ? entries : entries.filter((e) => e.scope_key === scopeFilter),
    [entries, scopeFilter],
  );

  const resourceGroupCounts = useMemo(() => {
    const counts: Record<ResourceGroup, number> = {
      all: scopedEntries.length,
      api: 0,
      webhooks: 0,
      streams: 0,
      pages: 0,
      assets: 0,
      other: 0,
    };
    for (const e of scopedEntries) {
      counts[classifyResourceGroup(e)] += 1;
    }
    return counts;
  }, [scopedEntries]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return scopedEntries.filter((e) => {
      if (resourceGroup !== "all" && classifyResourceGroup(e) !== resourceGroup) return false;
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
  }, [scopedEntries, resourceGroup, methodFilter, statusFilter, search]);

  const rowVirtualizer = useVirtualizer({
    count: filtered.length,
    getScrollElement: () => listParentRef.current,
    estimateSize: () => 62,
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

  useEffect(() => {
    if (!selected) return;
    if (selected.kind === "sse" && detailTab !== "sse") {
      setDetailTab("sse");
    } else if (selected.kind === "web_socket" && detailTab === "sse") {
      setDetailTab("ws");
    } else if (
      selected.kind === "http" &&
      ((detailTab === "ws" && selected.ws_frames.length === 0) ||
        (detailTab === "sse" && selected.sse_events.length === 0))
    ) {
      setDetailTab("request");
    }
  }, [selected?.id]);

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

  const visibleDiffReqHeaders = useMemo(
    () =>
      (diffResult?.request_headers ?? []).filter(
        (h) => !diffOnlyChanges || h.kind !== "unchanged",
      ),
    [diffResult, diffOnlyChanges],
  );

  const visibleDiffRespHeaders = useMemo(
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
          ? "flex h-full min-h-0 flex-col gap-3.5"
          : "flex h-[calc(100dvh-100px)] min-h-[520px] flex-col gap-3.5"
      }
    >
      {!embedded ? (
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
      ) : null}

      {embedded && capturePaused ? (
        <AlertBanner
          variant="warning"
          title={`Traffic capture is paused for ${formatScopeLabel(scopeFilter)}`}
          description="Requests continue forwarding to localhost normally."
          action={
            <Button size="xs" variant="outline" onClick={() => void handleToggleCapture()}>
              <PlayIcon className="size-3" />
              Resume
            </Button>
          }
        />
      ) : null}

      {/* Compact 2-Row Filter Card */}
      <div className="space-y-2.5 rounded-2xl bg-card p-3.5">
        {/* Row 1: Search + Tunnel Switcher + Method/Status + Capture Controls */}
        <div className="flex flex-wrap items-center gap-2">
          <SearchInput
            value={search}
            onChange={setSearch}
            placeholder="Search path, webhook provider, event, status…"
            wrapperClassName="min-w-[200px] flex-1"
            className="h-9 text-xs"
          />

          {scopeDirectory.totalScopes > 0 ? (
            <div className="inline-flex h-9 items-center overflow-hidden rounded-xl border border-input-border bg-input transition-colors hover:border-input-border-hover hover:bg-input-hover">
              <button
                type="button"
                onClick={() => {
                  setScopeSearch("");
                  setScopeModalOpen(true);
                }}
                className="flex h-full items-center gap-2 px-3 text-xs font-medium text-text-heading"
              >
                {scopeFilter === "ALL" ? (
                  <>
                    <PlugsConnectedIcon size={14} className="shrink-0 text-text-muted" />
                    <span>All Tunnels</span>
                    <span className="font-mono text-[11px] text-text-muted tabular-nums">
                      {entries.length}
                    </span>
                  </>
                ) : (
                  <>
                    <StatusDot
                      status={activeTunnelForScope ? "active" : "inactive"}
                      pulse={Boolean(activeTunnelForScope)}
                    />
                    <span className="max-w-[140px] truncate">
                      {formatScopeLabel(scopeFilter)}
                    </span>
                  </>
                )}
                <CaretUpDownIcon size={12} className="shrink-0 text-text-muted" />
              </button>
              {scopeFilter !== "ALL" ? (
                <button
                  type="button"
                  title="Show all tunnels"
                  onClick={() => setScopeFilter("ALL")}
                  className="flex h-full items-center border-l border-border-subtle px-2 text-text-muted transition-colors hover:bg-surface-hover hover:text-text-heading"
                >
                  <XIcon size={12} />
                </button>
              ) : null}
            </div>
          ) : null}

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
          {embedded ? (
            <div className="flex items-center gap-1.5">
              <Button
                size="sm"
                variant="outline"
                title={capturePaused ? "Resume capture" : "Pause capture"}
                onClick={() => void handleToggleCapture()}
              >
                {capturePaused ? <PlayIcon size={14} /> : <PauseIcon size={14} />}
                {capturePaused ? "Resume" : "Pause"}
              </Button>
              <Button
                size="icon-sm"
                variant="ghost"
                title={`Clear (${filtered.length})`}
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
                <TrashIcon size={14} />
              </Button>
            </div>
          ) : null}
        </div>

        {/* Row 2: Tab-Style Grouped Network Types */}
        <UnderlineTabs
          className="border-b-0"
          value={resourceGroup}
          onValueChange={(v) => setResourceGroup(v as ResourceGroup)}
          items={RESOURCE_GROUPS.map((group) => ({
            id: group.id,
            label: group.label,
            count: resourceGroupCounts[group.id] > 0 || group.id === "all"
              ? resourceGroupCounts[group.id]
              : undefined,
          }))}
          trailing={
            <div className="flex shrink-0 items-center gap-2">
              {activeTunnelForScope && onOpenTunnelDetail ? (
                <Button
                  size="xs"
                  variant="ghost"
                  onClick={() => onOpenTunnelDetail(activeTunnelForScope.id)}
                >
                  {activeTunnelForScope.name}
                  <ArrowUpRightIcon size={12} />
                </Button>
              ) : null}
              <span className="font-mono text-[11px] text-text-muted tabular-nums">
                {filtered.length} / {entries.length}
              </span>
            </div>
          }
        />
      </div>

      {/* Main Split View: Layered MasterDetailLayout */}
      <MasterDetailLayout
        masterWidth="lg"
        className="p-0"
        master={
          filtered.length === 0 ? (
            <div className="flex flex-1 items-center justify-center p-6">
              <EmptyState
                illustration={
                  entries.length === 0 ? (
                    <FeatureIllustration name="traces" size="md" />
                  ) : undefined
                }
                title={entries.length === 0 ? "Waiting for traffic" : "No matching requests"}
                description={
                  entries.length === 0
                    ? "HTTP, WebSocket, and SSE requests appear here live."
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
                      className={cn(
                        "flex flex-col justify-center gap-1 border-b border-border-subtle px-4 text-left transition-colors",
                        isSelected ? "bg-surface-active" : "hover:bg-surface-hover",
                      )}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-2 font-mono text-xs">
                          <MethodBadge method={entry.method} />
                          {entry.kind !== "http" ? (
                            <ProtocolBadge
                              protocol={entry.kind === "web_socket" ? "WS" : "SSE"}
                            />
                          ) : null}
                          {entry.mocked ? (
                            <Badge variant="secondary" className="px-1.5 py-0 text-[9.5px]">
                              MOCK
                            </Badge>
                          ) : null}
                          <span className="truncate font-medium text-text-heading">
                            {entry.path}
                          </span>
                        </div>
                        <span
                          className={cn(
                            "shrink-0 font-mono text-xs font-semibold tabular-nums",
                            entry.status >= 500
                              ? "text-destructive"
                              : entry.status >= 400
                                ? "text-warning"
                                : entry.status >= 300
                                  ? "text-info"
                                  : "text-success",
                          )}
                        >
                          {entry.status || "—"}
                        </span>
                      </div>
                      <div className="flex items-center justify-between gap-2 text-[11px] text-text-secondary">
                        <div className="flex min-w-0 items-center gap-1.5 truncate">
                          {entry.intercepted ? (
                            <span className="shrink-0 rounded-md bg-warning-soft px-1.5 py-0.5 text-[10px] font-medium text-warning">
                              Intercepted
                            </span>
                          ) : null}
                          {entry.decoded_webhook ? (
                            <span className="truncate rounded-md bg-brand-accent-soft px-1.5 py-0.5 text-[10px] font-medium text-foreground dark:text-brand-accent">
                              {entry.decoded_webhook.provider}
                              {entry.decoded_webhook.event_type
                                ? ` · ${entry.decoded_webhook.event_type}`
                                : ""}
                            </span>
                          ) : (
                            <span className="truncate text-[10.5px] text-text-hint">
                              {formatScopeLabel(entry.scope_key)}
                            </span>
                          )}
                        </div>
                        <span className="shrink-0 font-mono text-[10.5px] text-text-muted tabular-nums">
                          {formatDuration(entry.duration_ms)} · {formatUnixMs(entry.timestamp_unix_ms)}
                        </span>
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>
          )
        }
        detail={
          !selected ? (
            <div className="flex flex-1 items-center justify-center p-6">
              <EmptyState
                illustration={<FeatureIllustration name="traces" size="md" />}
                title="Select a request to inspect"
                description="View syntax-highlighted payloads, searchable headers, WS frames, AI SSE streams, diff responses, and export in 7 formats."
              />
            </div>
          ) : (
            <>
              <div className="flex flex-wrap items-center justify-between gap-3 border-b border-border-subtle px-5 py-3.5">
                <div className="min-w-0 space-y-0.5">
                  <div className="flex items-center gap-2 font-mono text-sm font-semibold text-text-heading">
                    <MethodBadge method={selected.method} />
                    <span className="selectable truncate">{selected.path}</span>
                    {selected.intercepted ? (
                      <Badge variant="outline" className="font-sans text-[10px] text-warning">
                        Intercepted
                      </Badge>
                    ) : null}
                  </div>
                  <p className="font-mono text-[11px] text-text-secondary tabular-nums">
                    <span
                      className={cn(
                        "font-semibold",
                        selected.status >= 500
                          ? "text-destructive"
                          : selected.status >= 400
                            ? "text-warning"
                            : "text-success",
                      )}
                    >
                      HTTP {selected.status}
                    </span>{" "}
                    · {formatDuration(selected.duration_ms)} · {formatScopeLabel(selected.scope_key)}
                  </p>
                </div>

                <div className="flex flex-wrap items-center gap-1.5">
                  <DropdownMenu>
                    <DropdownMenuTrigger
                      render={
                        <Button size="xs" variant="outline">
                          <PauseIcon size={13} />
                          Break
                        </Button>
                      }
                    />
                    <DropdownMenuContent align="end">
                      {(
                        [
                          { label: "Break on Request", phase: "request", maxHits: null },
                          { label: "Break on Response", phase: "response", maxHits: null },
                          { label: "Break on Both", phase: "both", maxHits: null },
                          { label: "Pause Next Request Only (One-Shot)", phase: "request", maxHits: 1 },
                        ] as const
                      ).map((opt) => (
                        <DropdownMenuItem
                          key={opt.label}
                          onClick={async () => {
                            const pathOnly = selected.path.split("?")[0] || "/";
                            const isWs = selected.kind === "web_socket";
                            try {
                              await ipc.upsertBreakpointRule({
                                id: "",
                                name: `${isWs ? "WS" : selected.method} ${pathOnly}`,
                                enabled: true,
                                phase: isWs ? "websocket" : opt.phase,
                                scope_key: selected.scope_key || null,
                                method: isWs ? null : selected.method,
                                path_pattern: pathOnly,
                                path_match_mode: "exact",
                                max_hits: opt.maxHits,
                              });
                              onRefreshRules?.();
                              toast.success(`Breakpoint set for ${selected.method} ${pathOnly}`);
                            } catch (err) {
                              toast.error(err instanceof Error ? err.message : String(err));
                            }
                          }}
                        >
                          {opt.label}
                        </DropdownMenuItem>
                      ))}
                    </DropdownMenuContent>
                  </DropdownMenu>

                  <DropdownMenu>
                    <DropdownMenuTrigger
                      render={
                        <Button size="xs" variant="outline">
                          <CopyIcon size={13} />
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
                    size="xs"
                    variant="outline"
                    disabled={entries.length < 2}
                    onClick={() => openDiffModal(selected)}
                  >
                    <ArrowsLeftRightIcon size={13} />
                    Diff
                  </Button>

                  <Button size="xs" variant="outline" onClick={() => openEditReplay(selected)}>
                    <PencilSimpleIcon size={13} />
                    Edit
                  </Button>

                  <Button
                    size="xs"
                    disabled={replaying}
                    onClick={() => void handleReplay(selected)}
                  >
                    <ArrowCounterClockwiseIcon size={13} />
                    Replay
                  </Button>

                  {aiConfig?.enabled ? (
                    <DropdownMenu>
                      <DropdownMenuTrigger
                        render={
                          <Button size="xs" variant="secondary" disabled={aiBusy}>
                            <SparkleIcon size={13} weight="duotone" />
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
                  ) : null}
                </div>
              </div>

              <div className="min-h-0 flex-1 space-y-4 overflow-y-auto p-5">
                {aiOutput ? (
                  <AlertBanner
                    variant="info"
                    title={aiOutputTitle}
                    description={
                      <pre className="selectable mt-2 max-h-60 overflow-auto whitespace-pre-wrap font-mono text-xs">
                        {aiOutput}
                      </pre>
                    }
                    action={<CopyButton value={aiOutput} size="xs" />}
                  />
                ) : null}

                {selected.decoded_webhook ? (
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
                ) : null}

                <UnderlineTabs
                  value={detailTab}
                  onValueChange={(v) =>
                    setDetailTab(v as "request" | "response" | "ws" | "sse")
                  }
                  items={[
                    {
                      id: "request",
                      label: `Request (${formatBytes(selected.request_body.length)})`,
                    },
                    {
                      id: "response",
                      label: `Response (${formatBytes(selected.response_body.length)})`,
                    },
                    ...(selected.kind === "web_socket" || selected.ws_frames.length > 0
                      ? [
                          {
                            id: "ws",
                            label: "WS Frames",
                            count: selected.ws_frames.length,
                          },
                        ]
                      : []),
                    ...(selected.kind === "sse" || selected.sse_events.length > 0
                      ? [
                          {
                            id: "sse",
                            label: "SSE / AI Stream",
                            count: selected.sse_events.length,
                          },
                        ]
                      : []),
                  ]}
                  trailing={
                    detailTab === "request" || detailTab === "response" ? (
                      <SearchInput
                        value={headerQuery}
                        onChange={setHeaderQuery}
                        placeholder="Filter headers…"
                        wrapperClassName="w-44"
                        className="h-7 rounded-lg text-[11px]"
                      />
                    ) : undefined
                  }
                />

                {detailTab === "request" ? (
                  <div className="space-y-4">
                    {(selected.proxy_rewrites ?? []).filter((rw) => rw.phase === "request").length >
                    0 ? (
                      <div className="space-y-2">
                        <div className="flex items-center justify-between">
                          <span className="text-xs font-medium text-text-secondary">
                            Proxy Rewrites (
                            {
                              (selected.proxy_rewrites ?? []).filter((rw) => rw.phase === "request")
                                .length
                            }
                            )
                          </span>
                          <span className="text-[11px] text-text-muted">Original → Rewritten</span>
                        </div>
                        <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested font-mono text-xs">
                          {(selected.proxy_rewrites ?? [])
                            .filter((rw) => rw.phase === "request")
                            .map((rw, idx) => (
                              <div key={`${rw.name}-${idx}`} className="space-y-1 px-4 py-2.5">
                                <div className="flex items-center justify-between gap-2">
                                  <span className="font-medium text-text-heading">{rw.name}</span>
                                  <span className="rounded bg-surface-recessed px-1.5 py-0.5 font-sans text-[10.5px] text-text-secondary">
                                    {rw.reason}
                                  </span>
                                </div>
                                {rw.original != null ? (
                                  <div className="break-all text-text-muted line-through">
                                    − {rw.original}
                                  </div>
                                ) : null}
                                {rw.rewritten != null ? (
                                  <div className="break-all text-success">+ {rw.rewritten}</div>
                                ) : (
                                  <div className="text-[11px] text-warning italic">(removed)</div>
                                )}
                              </div>
                            ))}
                        </div>
                      </div>
                    ) : null}
                    <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
                      {filterHeaders(selected.request_headers).map(([k, v], i) => (
                        <div
                          key={`${k}-${i}`}
                          className="grid grid-cols-[170px_1fr] gap-3 px-4 py-2 font-mono text-xs"
                        >
                          <span className="truncate text-text-secondary">{k}</span>
                          <span className="selectable break-all text-text-heading">{v}</span>
                        </div>
                      ))}
                    </div>
                    <div className="space-y-2">
                      <div className="flex items-center justify-between">
                        <span className="text-xs font-medium text-text-secondary">
                          Request Body ({formatBytes(selected.request_body.length)})
                        </span>
                        {reqBody ? <CopyButton value={reqPretty.formatted} size="xs" /> : null}
                      </div>
                      <CodeInput
                        readOnly
                        value={reqPretty.formatted || "(empty body)"}
                        language={reqLang}
                        minHeight="120px"
                        maxHeight="360px"
                      />
                    </div>
                  </div>
                ) : detailTab === "response" ? (
                  <div className="space-y-4">
                    {(selected.proxy_rewrites ?? []).filter((rw) => rw.phase === "response")
                      .length > 0 ? (
                      <div className="space-y-2">
                        <div className="flex items-center justify-between">
                          <span className="text-xs font-medium text-text-secondary">
                            Proxy Rewrites (
                            {
                              (selected.proxy_rewrites ?? []).filter(
                                (rw) => rw.phase === "response",
                              ).length
                            }
                            )
                          </span>
                          <span className="text-[11px] text-text-muted">Original → Rewritten</span>
                        </div>
                        <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested font-mono text-xs">
                          {(selected.proxy_rewrites ?? [])
                            .filter((rw) => rw.phase === "response")
                            .map((rw, idx) => (
                              <div key={`${rw.name}-${idx}`} className="space-y-1 px-4 py-2.5">
                                <div className="flex items-center justify-between gap-2">
                                  <span className="font-medium text-text-heading">
                                    {rw.target === "body" ? `Body: ${rw.name}` : rw.name}
                                  </span>
                                  <span className="rounded bg-surface-recessed px-1.5 py-0.5 font-sans text-[10.5px] text-text-secondary">
                                    {rw.reason}
                                  </span>
                                </div>
                                {rw.original != null ? (
                                  <div className="break-all text-text-muted line-through">
                                    − {rw.original}
                                  </div>
                                ) : null}
                                {rw.rewritten != null ? (
                                  <div className="break-all text-success">+ {rw.rewritten}</div>
                                ) : (
                                  <div className="text-[11px] text-warning italic">(removed)</div>
                                )}
                              </div>
                            ))}
                        </div>
                      </div>
                    ) : null}
                    <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
                      {filterHeaders(selected.response_headers).map(([k, v], i) => (
                        <div
                          key={`${k}-${i}`}
                          className="grid grid-cols-[170px_1fr] gap-3 px-4 py-2 font-mono text-xs"
                        >
                          <span className="truncate text-text-secondary">{k}</span>
                          <span className="selectable break-all text-text-heading">{v}</span>
                        </div>
                      ))}
                    </div>
                    <div className="space-y-2">
                      <div className="flex items-center justify-between">
                        <span className="text-xs font-medium text-text-secondary">
                          Response Body ({formatBytes(selected.response_body.length)})
                        </span>
                        {respBody ? <CopyButton value={respPretty.formatted} size="xs" /> : null}
                      </div>
                      <CodeInput
                        readOnly
                        value={respPretty.formatted || "(empty body)"}
                        language={respLang}
                        minHeight="140px"
                        maxHeight="400px"
                      />
                    </div>
                  </div>
                ) : detailTab === "ws" ? (
                  <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
                    {selected.ws_frames.map((frame) => (
                      <div key={frame.seq} className="space-y-1.5 px-4 py-3 font-mono text-xs">
                        <div className="flex items-center justify-between text-[11px] text-text-secondary">
                          <span className="flex items-center gap-2">
                            <span className="text-text-hint">#{frame.seq}</span>
                            <Badge variant="outline" className="text-[10px]">
                              {frame.direction === "client_to_server" ? "C → S" : "S → C"}
                            </Badge>
                            <span>{frame.opcode}</span>
                          </span>
                          <span className="tabular-nums">{formatBytes(frame.size_bytes)}</span>
                        </div>
                        <pre className="selectable overflow-auto whitespace-pre-wrap rounded-lg bg-surface-recessed p-2.5 text-[11px] text-text-heading">
                          {frame.payload_preview}
                        </pre>
                      </div>
                    ))}
                  </div>
                ) : (
                  <AiStreamViewer events={selected.sse_events} />
                )}
              </div>
            </>
          )
        }
      />

      {/* Edit & Replay Modal */}
      <Modal
        open={editOpen}
        onOpenChange={setEditOpen}
        size="lg"
        title="Edit & Replay Request"
        description="Modify method, path, query parameters, headers, or body and replay directly to localhost."
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setEditOpen(false)}>
              Cancel
            </Button>
            <Button size="sm" disabled={replaying} onClick={() => void submitEditReplay()}>
              Send Replay
            </Button>
          </div>
        }
      >
        <div className="max-h-[65vh] space-y-4 overflow-y-auto pr-1">
          <div className="grid grid-cols-[120px_1fr] gap-3">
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
            label="Target Base URL"
            optional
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

      {/* Response Diff Modal */}
      <Modal
        open={diffOpen}
        onOpenChange={setDiffOpen}
        size="xl"
        title="Compare Requests"
        description="See what changed between two requests, including headers and response body."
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

          <div className="flex items-center justify-between gap-3 rounded-xl bg-card-nested px-4 py-2.5">
            <span className="text-xs font-medium text-text-title">
              Only show changed headers &amp; lines
            </span>
            <Switch
              size="sm"
              checked={diffOnlyChanges}
              onCheckedChange={setDiffOnlyChanges}
              aria-label="Only show changed headers and lines"
            />
          </div>

          {diffResult ? (
            <div className="space-y-4">
              <div className="flex flex-wrap items-center gap-4 font-mono text-xs text-text-secondary tabular-nums">
                <span>
                  Status:{" "}
                  <strong className="text-text-heading">
                    {diffResult.left_status} → {diffResult.right_status}
                  </strong>
                </span>
                <span>
                  Latency delta:{" "}
                  <strong className="text-text-heading">
                    {diffResult.duration_delta_ms >= 0 ? "+" : ""}
                    {diffResult.duration_delta_ms}ms
                  </strong>
                </span>
              </div>

              {visibleDiffReqHeaders.length > 0 ? (
                <div className="space-y-1.5">
                  <p className="text-[11px] font-semibold tracking-wider text-text-hint uppercase">
                    Request Headers
                  </p>
                  <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested font-mono text-xs">
                    {visibleDiffReqHeaders.map((h) => (
                      <div
                        key={`req-${h.name}`}
                        className="grid grid-cols-[160px_1fr_1fr] gap-2 px-3.5 py-2"
                      >
                        <span className="truncate text-text-secondary">{h.name}</span>
                        <span className="truncate text-destructive">{h.left ?? "—"}</span>
                        <span className="truncate text-success">{h.right ?? "—"}</span>
                      </div>
                    ))}
                  </div>
                </div>
              ) : null}

              {visibleDiffRespHeaders.length > 0 ? (
                <div className="space-y-1.5">
                  <p className="text-[11px] font-semibold tracking-wider text-text-hint uppercase">
                    Response Headers
                  </p>
                  <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested font-mono text-xs">
                    {visibleDiffRespHeaders.map((h) => (
                      <div
                        key={`resp-${h.name}`}
                        className="grid grid-cols-[160px_1fr_1fr] gap-2 px-3.5 py-2"
                      >
                        <span className="truncate text-text-secondary">{h.name}</span>
                        <span className="truncate text-destructive">{h.left ?? "—"}</span>
                        <span className="truncate text-success">{h.right ?? "—"}</span>
                      </div>
                    ))}
                  </div>
                </div>
              ) : null}

              <pre className="selectable max-h-80 overflow-auto rounded-xl bg-surface-recessed p-3.5 font-mono text-xs">
                {visibleDiffLines.length === 0 ? (
                  <span className="text-text-muted">Response bodies are identical.</span>
                ) : (
                  visibleDiffLines.map((line, i) => (
                    <div
                      key={i}
                      className={
                        line.kind === "added"
                          ? "bg-success-soft px-1 text-success"
                          : line.kind === "removed"
                            ? "bg-destructive-soft px-1 text-destructive"
                            : "px-1 text-text-secondary"
                      }
                    >
                      {line.kind === "added" ? "+ " : line.kind === "removed" ? "- " : "  "}
                      {line.text}
                    </div>
                  ))
                )}
              </pre>
            </div>
          ) : null}
        </div>
      </Modal>

      {/* Tunnel Scope Switcher Modal */}
      <Modal
        open={scopeModalOpen}
        onOpenChange={setScopeModalOpen}
        size="md"
        title="Filter by Tunnel"
        description="Choose a tunnel to focus the traffic stream."
      >
        <div className="space-y-4">
          {scopeDirectory.totalScopes > 3 ? (
            <SearchInput
              value={scopeSearch}
              onChange={setScopeSearch}
              placeholder="Search by name, domain, or local port…"
              className="h-9 text-xs"
              autoFocus
            />
          ) : null}

          <div className="max-h-[380px] space-y-4 overflow-y-auto pr-0.5">
            {!scopeSearch.trim() ? (
              <button
                type="button"
                onClick={() => {
                  setScopeFilter("ALL");
                  setScopeModalOpen(false);
                }}
                className={cn(
                  "flex w-full items-center justify-between gap-3 rounded-xl px-3.5 py-2.5 text-left transition-colors",
                  scopeFilter === "ALL"
                    ? "bg-surface-active text-text-heading"
                    : "bg-card-nested text-text-heading hover:bg-surface-hover",
                )}
              >
                <div className="flex min-w-0 items-center gap-2.5">
                  <PlugsConnectedIcon size={15} weight="duotone" className="shrink-0 text-text-muted" />
                  <div className="min-w-0">
                    <p className="text-[13px] font-medium">All Tunnels</p>
                    <p className="text-[11px] text-text-secondary">
                      {entries.length.toLocaleString()} request{entries.length === 1 ? "" : "s"} across{" "}
                      {scopeDirectory.totalScopes} tunnel{scopeDirectory.totalScopes === 1 ? "" : "s"}
                    </p>
                  </div>
                </div>
                {scopeFilter === "ALL" ? (
                  <CheckIcon size={15} weight="bold" className="shrink-0 text-foreground dark:text-brand-accent" />
                ) : null}
              </button>
            ) : null}

            {filteredScopeDirectory.active.length > 0 ? (
              <div className="space-y-1.5">
                <p className="px-1 text-[11px] font-medium text-text-muted">Active</p>
                <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
                  {filteredScopeDirectory.active.map((item) => {
                    const selectedItem = scopeFilter === item.scopeKey;
                    return (
                      <button
                        key={item.scopeKey}
                        type="button"
                        onClick={() => {
                          setScopeFilter(item.scopeKey);
                          setScopeModalOpen(false);
                        }}
                        className={cn(
                          "flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left transition-colors",
                          selectedItem ? "bg-surface-active" : "hover:bg-surface-hover",
                        )}
                      >
                        <div className="min-w-0 flex-1 space-y-0.5">
                          <div className="flex items-center gap-2">
                            <StatusDot status="active" pulse />
                            <span className="truncate text-[13px] font-medium text-text-heading">
                              {item.label}
                            </span>
                            <ProtocolBadge protocol={item.tunnel.kind} />
                          </div>
                          <p className="truncate pl-4 font-mono text-[11px] text-text-secondary">
                            {item.publicHost
                              ? `${item.publicHost} → ${item.localTarget}`
                              : item.localTarget}
                          </p>
                        </div>

                        <div className="flex shrink-0 items-center gap-2.5">
                          <div className="text-right font-mono text-[11px] tabular-nums">
                            <span className="text-text-secondary">{item.count} req</span>
                            {item.errors > 0 ? (
                              <span className="ml-1.5 text-destructive">{item.errors} err</span>
                            ) : null}
                          </div>
                          {selectedItem ? (
                            <CheckIcon
                              size={15}
                              weight="bold"
                              className="text-foreground dark:text-brand-accent"
                            />
                          ) : null}
                        </div>
                      </button>
                    );
                  })}
                </div>
              </div>
            ) : null}

            {filteredScopeDirectory.stopped.length > 0 ? (
              <div className="space-y-1.5">
                <p className="px-1 text-[11px] font-medium text-text-muted">Stopped</p>
                <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
                  {filteredScopeDirectory.stopped.map((item) => {
                    const selectedItem = scopeFilter === item.scopeKey;
                    return (
                      <button
                        key={item.scopeKey}
                        type="button"
                        onClick={() => {
                          setScopeFilter(item.scopeKey);
                          setScopeModalOpen(false);
                        }}
                        className={cn(
                          "flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left transition-colors",
                          selectedItem ? "bg-surface-active" : "hover:bg-surface-hover",
                        )}
                      >
                        <div className="min-w-0 flex-1 space-y-0.5">
                          <div className="flex items-center gap-2">
                            <StatusDot status="inactive" />
                            <span className="truncate text-[13px] font-medium text-text-heading">
                              {item.label}
                            </span>
                            <span className="shrink-0 font-mono text-[10.5px] text-text-muted tabular-nums">
                              {formatUnixMs(item.lastSeenMs)}
                            </span>
                          </div>
                          <p className="truncate pl-4 font-mono text-[11px] text-text-secondary">
                            {item.sampleReq}
                          </p>
                        </div>

                        <div className="flex shrink-0 items-center gap-2.5">
                          <div className="text-right font-mono text-[11px] tabular-nums">
                            <span className="text-text-secondary">{item.count} req</span>
                            {item.errors > 0 ? (
                              <span className="ml-1.5 text-destructive">{item.errors} err</span>
                            ) : null}
                          </div>
                          {selectedItem ? (
                            <CheckIcon
                              size={15}
                              weight="bold"
                              className="text-foreground dark:text-brand-accent"
                            />
                          ) : null}
                        </div>
                      </button>
                    );
                  })}
                </div>
              </div>
            ) : null}

            {filteredScopeDirectory.active.length === 0 &&
            filteredScopeDirectory.stopped.length === 0 ? (
              <p className="rounded-xl bg-card-nested px-4 py-6 text-center text-xs text-text-secondary">
                No tunnels match your search.
              </p>
            ) : null}
          </div>
        </div>
      </Modal>
    </div>
  );
}
