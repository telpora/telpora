import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ArrowDownIcon,
  ArrowRightIcon,
  ArrowUpIcon,
  ArrowsLeftRightIcon,
  BookmarkSimpleIcon,
  ClockIcon,
  CodeIcon,
  FastForwardIcon,
  PauseCircleIcon,
  PlayIcon,
  ProhibitIcon,
  SparkleIcon,
  XCircleIcon,
} from "@phosphor-icons/react";
import type {
  BreakpointResolution,
  ManagedTunnel,
  MockRule,
  PausedRequest,
} from "@telpora/shared";
import {
  AlertBanner,
  Badge,
  Button,
  CodeInput,
  EmptyState,
  FeatureIllustration,
  KeyValueInput,
  MasterDetailLayout,
  MethodBadge,
  NumberInput,
  SelectInput,
  Switch,
  TextInput,
  UnderlineTabs,
  cn,
  toast,
  type KeyValuePair,
} from "@telpora/ui";
import { decodeUtf8Bytes, encodeUtf8Bytes, formatBytes } from "../../lib/format";
import { ipc } from "../../lib/ipc";

const FAULT_PRESETS: Array<{ label: string; status: number; body: string }> = [
  {
    label: "500 Error",
    status: 500,
    body: JSON.stringify({ error: "internal_server_error", message: "Simulated 500 fault" }, null, 2),
  },
  {
    label: "429 Rate Limit",
    status: 429,
    body: JSON.stringify({ error: "rate_limited", retry_after: 30 }, null, 2),
  },
  {
    label: "401 Unauth",
    status: 401,
    body: JSON.stringify({ error: "unauthorized", message: "Invalid or expired token" }, null, 2),
  },
  {
    label: "503 Unavailable",
    status: 503,
    body: JSON.stringify({ error: "service_unavailable", message: "Upstream maintenance" }, null, 2),
  },
];

const QUICK_STATUS_CODES = [200, 201, 400, 401, 403, 404, 422, 429, 500, 503];

function parseQueryFromPath(path: string): { basePath: string; params: KeyValuePair[] } {
  const idx = path.indexOf("?");
  if (idx === -1) return { basePath: path, params: [] };
  const basePath = path.slice(0, idx);
  const sp = new URLSearchParams(path.slice(idx + 1));
  const params: KeyValuePair[] = [];
  sp.forEach((value, key) => params.push({ key, value }));
  return { basePath, params };
}

function buildPathWithQuery(basePath: string, params: KeyValuePair[]): string {
  const sp = new URLSearchParams();
  for (const p of params) {
    if (p.key.trim()) sp.append(p.key.trim(), p.value);
  }
  const qs = sp.toString();
  return qs ? `${basePath}?${qs}` : basePath;
}

function formatCountdown(expiresAtMs: number | undefined, nowMs: number): {
  text: string;
  tone: "normal" | "warning" | "destructive";
} {
  if (!expiresAtMs || expiresAtMs <= 0) return { text: "—", tone: "normal" };
  const remainingSec = Math.max(0, Math.ceil((expiresAtMs - nowMs) / 1000));
  const m = Math.floor(remainingSec / 60);
  const s = remainingSec % 60;
  const text = `${m}:${String(s).padStart(2, "0")}`;
  const tone = remainingSec <= 10 ? "destructive" : remainingSec <= 30 ? "warning" : "normal";
  return { text, tone };
}

function computeLineDiff(
  original: string,
  edited: string,
): Array<{ kind: "same" | "added" | "removed"; text: string }> {
  const a = original.split("\n");
  const b = edited.split("\n");
  const out: Array<{ kind: "same" | "added" | "removed"; text: string }> = [];
  const maxLen = Math.max(a.length, b.length);
  for (let i = 0; i < maxLen; i += 1) {
    const left = a[i];
    const right = b[i];
    if (left === right && left !== undefined) {
      out.push({ kind: "same", text: left });
    } else {
      if (left !== undefined) out.push({ kind: "removed", text: left });
      if (right !== undefined) out.push({ kind: "added", text: right });
    }
  }
  return out;
}

export interface PausedWorkbenchProps {
  pausedRequests: PausedRequest[];
  tunnels: ManagedTunnel[];
  autoFocus: boolean;
  onToggleAutoFocus: (next: boolean) => void;
  onResolved: () => void;
  onOpenRules: () => void;
  onSaveAsMock: (mock: MockRule) => Promise<void>;
}

export function PausedWorkbench({
  pausedRequests,
  tunnels,
  autoFocus,
  onToggleAutoFocus,
  onResolved,
  onOpenRules,
  onSaveAsMock,
}: PausedWorkbenchProps) {
  const [selectedId, setSelectedId] = useState<string | null>(pausedRequests[0]?.id ?? null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [batchBusy, setBatchBusy] = useState(false);

  // Live 1-second countdown ticker while anything is paused
  useEffect(() => {
    if (pausedRequests.length === 0) return;
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [pausedRequests.length]);

  // Keep selection valid
  useEffect(() => {
    if (pausedRequests.length === 0) {
      setSelectedId(null);
      return;
    }
    if (!selectedId || !pausedRequests.some((p) => p.id === selectedId)) {
      setSelectedId(pausedRequests[0].id);
    }
  }, [pausedRequests, selectedId]);

  const active = useMemo(
    () => pausedRequests.find((p) => p.id === selectedId) ?? pausedRequests[0] ?? null,
    [pausedRequests, selectedId],
  );

  const resolveTunnelLabel = useCallback(
    (item: PausedRequest) => {
      const t = tunnels.find((tun) => tun.scope_key === item.scope_key);
      if (t) return t.name || t.public_urls[0]?.replace(/^https?:\/\//, "") || t.local_target;
      return item.tunnel_name || item.host || "Active tunnel";
    },
    [tunnels],
  );

  const handleBatchResolve = async (abort: boolean) => {
    setBatchBusy(true);
    try {
      const count = await ipc.resolveAllPausedRequests(abort);
      toast.success(
        abort
          ? `Dropped ${count} paused item${count === 1 ? "" : "s"}`
          : `Forwarded ${count} paused item${count === 1 ? "" : "s"}`,
      );
      onResolved();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setBatchBusy(false);
    }
  };

  if (pausedRequests.length === 0) {
    return (
      <div className="flex min-h-0 flex-1 flex-col items-center justify-center p-8">
        <div className="mx-auto max-w-[460px]">
          <EmptyState
            illustration={<FeatureIllustration name="traces" size="md" />}
            title="No paused traffic"
            description="Requests, responses, and WebSocket messages matching an active breakpoint pause here so you can inspect, mutate, delay, mock, or drop them live."
            action={
              <Button size="sm" variant="outline" onClick={onOpenRules}>
                Configure Breakpoints
              </Button>
            }
          />
        </div>
      </div>
    );
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-hidden px-5 py-4">
      {/* Compact Batch Header Bar */}
      <div className="mb-3 flex flex-wrap items-center justify-between gap-3 rounded-2xl bg-card px-4 py-2.5">
        <div className="flex items-center gap-2.5 text-xs">
          <PauseCircleIcon size={16} weight="duotone" className="text-warning" />
          <span className="font-semibold text-text-heading">
            {pausedRequests.length} paused item{pausedRequests.length === 1 ? "" : "s"}
          </span>
          <span className="hidden text-text-hint sm:inline">·</span>
          <span className="hidden text-text-secondary sm:inline">
            ⌘↵ Send · ⇧⌘↵ Break on Response · ⌘⌫ Drop
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-3">
          <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-text-secondary">
            <Switch
              size="sm"
              checked={autoFocus}
              onCheckedChange={onToggleAutoFocus}
              aria-label="Auto-focus Paused tab on hit"
            />
            <span>Auto-focus on hit</span>
          </label>
          <div className="flex items-center gap-1.5">
            <Button
              size="xs"
              variant="outline"
              disabled={batchBusy}
              onClick={() => void handleBatchResolve(false)}
            >
              <FastForwardIcon size={13} />
              Forward All
            </Button>
            <Button
              size="xs"
              variant="ghost"
              disabled={batchBusy}
              className="text-text-secondary hover:bg-destructive-soft hover:text-destructive"
              onClick={() => void handleBatchResolve(true)}
            >
              <XCircleIcon size={13} />
              Drop All
            </Button>
          </div>
        </div>
      </div>

      {/* Master-Detail Split */}
      <MasterDetailLayout
        masterWidth="md"
        className="min-h-0 flex-1"
        master={
          <div className="divide-y divide-border-subtle overflow-y-auto">
            {pausedRequests.map((item) => {
              const isSelected = item.id === active?.id;
              const phase = item.phase ?? "request";
              const countdown = formatCountdown(item.expires_at_unix_ms, nowMs);
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setSelectedId(item.id)}
                  className={cn(
                    "flex w-full flex-col gap-1.5 px-3.5 py-3 text-left transition-colors",
                    isSelected ? "bg-surface-active" : "hover:bg-surface-hover",
                  )}
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex min-w-0 items-center gap-1.5">
                      <PhasePill phase={phase} wsDirection={item.ws_direction} />
                      {phase === "response" && item.response_status ? (
                        <span
                          className={cn(
                            "font-mono text-[11px] font-semibold tabular-nums",
                            item.response_status >= 500
                              ? "text-destructive"
                              : item.response_status >= 400
                                ? "text-warning"
                                : "text-success",
                          )}
                        >
                          {item.response_status}
                        </span>
                      ) : phase !== "websocket" ? (
                        <MethodBadge method={item.method} />
                      ) : null}
                      <span className="truncate font-mono text-xs font-medium text-text-heading">
                        {item.path}
                      </span>
                    </div>
                    <span
                      className={cn(
                        "inline-flex shrink-0 items-center gap-1 font-mono text-[11px] tabular-nums",
                        countdown.tone === "destructive"
                          ? "font-semibold text-destructive"
                          : countdown.tone === "warning"
                            ? "font-semibold text-warning"
                            : "text-text-muted",
                      )}
                    >
                      <ClockIcon size={11} />
                      {countdown.text}
                    </span>
                  </div>
                  <div className="flex items-center justify-between gap-2 text-[11px] text-text-secondary">
                    <span className="truncate">{resolveTunnelLabel(item)}</span>
                    <span className="shrink-0 truncate text-text-muted">{item.rule_name}</span>
                  </div>
                </button>
              );
            })}
          </div>
        }
        detail={
          active ? (
            <PausedItemEditor
              key={active.id}
              item={active}
              tunnelLabel={resolveTunnelLabel(active)}
              nowMs={nowMs}
              onResolved={onResolved}
              onSaveAsMock={onSaveAsMock}
            />
          ) : null
        }
      />
    </div>
  );
}

function PhasePill({
  phase,
  wsDirection,
}: {
  phase: PausedRequest["phase"];
  wsDirection?: PausedRequest["ws_direction"];
}) {
  if (phase === "response") {
    return (
      <Badge variant="secondary" className="px-1.5 py-0 font-mono text-[10px] text-info">
        RES
      </Badge>
    );
  }
  if (phase === "websocket") {
    return (
      <Badge variant="secondary" className="inline-flex items-center gap-0.5 px-1.5 py-0 font-mono text-[10px]">
        WS
        {wsDirection === "client_to_server" ? (
          <ArrowUpIcon size={10} weight="bold" />
        ) : (
          <ArrowDownIcon size={10} weight="bold" />
        )}
      </Badge>
    );
  }
  return (
    <Badge variant="secondary" className="px-1.5 py-0 font-mono text-[10px] text-warning">
      REQ
    </Badge>
  );
}

function PausedItemEditor({
  item,
  tunnelLabel,
  nowMs,
  onResolved,
  onSaveAsMock,
}: {
  item: PausedRequest;
  tunnelLabel: string;
  nowMs: number;
  onResolved: () => void;
  onSaveAsMock: (mock: MockRule) => Promise<void>;
}) {
  const phase = item.phase ?? "request";
  const initialReqBody = useMemo(() => decodeUtf8Bytes(item.body), [item.body]);
  const initialRespBody = useMemo(
    () => decodeUtf8Bytes(item.response_body ?? []),
    [item.response_body],
  );

  // Request phase state
  const [reqTab, setReqTab] = useState<"body" | "headers" | "query" | "respond">("body");
  const [method, setMethod] = useState(item.method);
  const [path, setPath] = useState(item.path);
  const [queryParams, setQueryParams] = useState<KeyValuePair[]>(
    () => parseQueryFromPath(item.path).params,
  );
  const [reqHeaders, setReqHeaders] = useState<KeyValuePair[]>(() =>
    item.headers.map(([key, value]) => ({ key, value })),
  );
  const [reqBody, setReqBody] = useState(initialReqBody);
  const [reqBodyTouched, setReqBodyTouched] = useState(false);

  // Custom response / Response phase state
  const [resTab, setResTab] = useState<"body" | "headers" | "request">("body");
  const [respStatus, setRespStatus] = useState<number | "">(
    phase === "response" ? (item.response_status ?? 200) : 200,
  );
  const [respHeaders, setRespHeaders] = useState<KeyValuePair[]>(() =>
    phase === "response" && (item.response_headers?.length ?? 0) > 0
      ? (item.response_headers ?? []).map(([key, value]) => ({ key, value }))
      : [{ key: "content-type", value: "application/json" }],
  );
  const [respBody, setRespBody] = useState(() =>
    phase === "response" ? initialRespBody : '{\n  "intercepted": true\n}',
  );
  const [respBodyTouched, setRespBodyTouched] = useState(false);

  // WebSocket frame state
  const [wsBody, setWsBody] = useState(initialReqBody);
  const [wsBodyTouched, setWsBodyTouched] = useState(false);

  // Shared controls
  const [delayMs, setDelayMs] = useState<number | "">("");
  const [showDiff, setShowDiff] = useState(false);
  const [busy, setBusy] = useState(false);

  // Bidirectional Path <-> Query Params sync
  const handlePathChange = (nextPath: string) => {
    setPath(nextPath);
    setQueryParams(parseQueryFromPath(nextPath).params);
  };

  const handleQueryParamsChange = (nextParams: KeyValuePair[]) => {
    setQueryParams(nextParams);
    const { basePath } = parseQueryFromPath(path);
    setPath(buildPathWithQuery(basePath, nextParams));
  };

  const isDirty = useMemo(() => {
    if (phase === "request") {
      return method !== item.method || path !== item.path || reqBodyTouched;
    }
    if (phase === "response") {
      return (
        (typeof respStatus === "number" && respStatus !== (item.response_status ?? 200)) ||
        respBodyTouched
      );
    }
    return wsBodyTouched;
  }, [phase, method, item.method, path, item.path, reqBodyTouched, respStatus, item.response_status, respBodyTouched, wsBodyTouched]);

  const countdown = formatCountdown(item.expires_at_unix_ms, nowMs);

  const resolve = useCallback(
    async (payload: BreakpointResolution, message: string) => {
      setBusy(true);
      try {
        await ipc.resolvePausedRequest(item.id, payload);
        toast.success(message);
        onResolved();
      } catch (err) {
        toast.error(err instanceof Error ? err.message : String(err));
      } finally {
        setBusy(false);
      }
    },
    [item.id, onResolved],
  );

  const handlePrimaryAction = useCallback(
    (breakOnResponse = false) => {
      const delay = typeof delayMs === "number" && delayMs > 0 ? delayMs : undefined;
      if (phase === "request") {
        if (reqTab === "respond" && !breakOnResponse) {
          const st = typeof respStatus === "number" ? respStatus : 200;
          void resolve(
            {
              action: "respond",
              status: st,
              headers: respHeaders
                .filter((h) => h.key.trim())
                .map((h) => [h.key.trim(), h.value]),
              body: encodeUtf8Bytes(respBody),
              delay_ms: delay,
            },
            `Sent HTTP ${st} custom response`,
          );
          return;
        }
        void resolve(
          {
            action: "continue",
            method,
            path: path.trim() || item.path,
            headers: reqHeaders
              .filter((h) => h.key.trim())
              .map((h) => [h.key.trim(), h.value]),
            body: reqBodyTouched || !(item.body_truncated || item.body_is_binary)
              ? encodeUtf8Bytes(reqBody)
              : null,
            break_on_response: breakOnResponse,
            delay_ms: delay,
          },
          breakOnResponse
            ? "Forwarded — will pause again on response"
            : "Request forwarded",
        );
      } else if (phase === "response") {
        const st = typeof respStatus === "number" ? respStatus : (item.response_status ?? 200);
        void resolve(
          {
            action: "continue_response",
            status: st,
            headers: respHeaders
              .filter((h) => h.key.trim())
              .map((h) => [h.key.trim(), h.value]),
            body:
              respBodyTouched || !(item.response_body_truncated || item.response_body_is_binary)
                ? encodeUtf8Bytes(respBody)
                : null,
            delay_ms: delay,
          },
          `Response HTTP ${st} released`,
        );
      } else {
        void resolve(
          {
            action: "continue_ws_frame",
            payload: wsBodyTouched ? encodeUtf8Bytes(wsBody) : null,
            is_binary: item.ws_opcode === "binary",
            delay_ms: delay,
          },
          "WebSocket frame sent",
        );
      }
    },
    [
      delayMs,
      phase,
      reqTab,
      respStatus,
      respHeaders,
      respBody,
      resolve,
      method,
      path,
      item.path,
      item.body_truncated,
      item.body_is_binary,
      item.response_status,
      item.response_body_truncated,
      item.response_body_is_binary,
      item.ws_opcode,
      reqHeaders,
      reqBodyTouched,
      reqBody,
      respBodyTouched,
      wsBodyTouched,
      wsBody,
    ],
  );

  // Keyboard shortcuts: Cmd+Enter (Send), Shift+Cmd+Enter (Forward & Break on Response), Cmd+Backspace (Drop)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (busy) return;
      if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
        e.preventDefault();
        handlePrimaryAction(phase === "request" && e.shiftKey);
      } else if ((e.metaKey || e.ctrlKey) && e.key === "Backspace") {
        e.preventDefault();
        if (phase === "websocket") {
          void resolve({ action: "drop_ws_frame" }, "WebSocket frame dropped");
        } else {
          void resolve(
            { action: "abort", reason: "Dropped in Workbench" },
            "Dropped at breakpoint",
          );
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, handlePrimaryAction, phase, resolve]);

  const tryPrettify = (current: string, setter: (v: string) => void, onTouch: () => void) => {
    try {
      const parsed = JSON.parse(current);
      setter(JSON.stringify(parsed, null, 2));
      onTouch();
    } catch {
      toast.error("Body is not valid JSON");
    }
  };

  const handleSaveResponseAsMock = async () => {
    const pathOnly = item.path.split("?")[0] || "/";
    const st = typeof respStatus === "number" ? respStatus : (item.response_status ?? 200);
    await onSaveAsMock({
      id: "",
      name: `Mock ${item.method} ${pathOnly}`,
      enabled: true,
      scope_key: item.scope_key || null,
      method: item.method,
      path_pattern: pathOnly,
      status: st,
      headers: respHeaders
        .filter((h) => h.key.trim())
        .map((h) => [h.key.trim(), h.value]),
      body: respBody,
      delay_ms: typeof delayMs === "number" && delayMs > 0 ? delayMs : 0,
    });
  };

  const diffOriginal = phase === "response" ? initialRespBody : initialReqBody;
  const diffEdited = phase === "response" ? respBody : phase === "websocket" ? wsBody : reqBody;
  const diffLines = useMemo(
    () => (showDiff ? computeLineDiff(diffOriginal, diffEdited) : []),
    [showDiff, diffOriginal, diffEdited],
  );

  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-border-subtle px-5 py-3">
        <div className="min-w-0 space-y-0.5">
          <div className="flex items-center gap-2">
            <PhasePill phase={phase} wsDirection={item.ws_direction} />
            {phase !== "websocket" ? <MethodBadge method={item.method} /> : null}
            <span className="truncate font-mono text-sm font-semibold text-text-heading">
              {item.path}
            </span>
            {isDirty ? (
              <Badge variant="outline" className="text-[10px] text-warning">
                Modified
              </Badge>
            ) : null}
          </div>
          <p className="text-xs text-text-secondary">
            {tunnelLabel} · Rule: <span className="text-text-title">{item.rule_name}</span>
            {item.response_decoded_from ? ` · decoded ${item.response_decoded_from}` : ""}
          </p>
        </div>

        <div className="flex items-center gap-2">
          <span
            className={cn(
              "inline-flex items-center gap-1 rounded-lg bg-surface-recessed px-2 py-1 font-mono text-[11px] tabular-nums",
              countdown.tone === "destructive"
                ? "text-destructive"
                : countdown.tone === "warning"
                  ? "text-warning"
                  : "text-text-secondary",
            )}
          >
            <ClockIcon size={12} />
            {countdown.text}
          </span>
          <Button
            size="xs"
            variant={showDiff ? "secondary" : "outline"}
            onClick={() => setShowDiff((v) => !v)}
          >
            <ArrowsLeftRightIcon size={13} />
            {showDiff ? "Hide Diff" : "Diff"}
          </Button>
        </div>
      </div>

      {/* Scrollable Editor Body */}
      <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-5 py-4">
        {showDiff ? (
          <div className="space-y-2">
            <p className="text-xs font-medium text-text-secondary">
              Body Changes vs Original Snapshot
            </p>
            <pre className="selectable max-h-80 overflow-auto rounded-xl bg-surface-recessed p-3.5 font-mono text-xs">
              {diffLines.map((line, i) => (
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
              ))}
            </pre>
          </div>
        ) : phase === "request" ? (
          <>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-[120px_1fr_110px]">
              <SelectInput
                label="Method"
                value={method}
                onChange={setMethod}
                options={["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"].map((m) => ({
                  value: m,
                  label: m,
                }))}
              />
              <TextInput label="Path" value={path} onChange={handlePathChange} />
              <NumberInput
                label="Delay (ms)"
                min={0}
                max={60000}
                placeholder="0"
                value={delayMs}
                onChange={setDelayMs}
              />
            </div>

            <UnderlineTabs
              value={reqTab}
              onValueChange={(v) => setReqTab(v as typeof reqTab)}
              items={[
                { id: "body", label: "Body" },
                { id: "headers", label: "Headers", count: reqHeaders.length },
                { id: "query", label: "Query Params", count: queryParams.length || undefined },
                { id: "respond", label: "Custom Response" },
              ]}
            />

            {reqTab === "body" ? (
              <div className="space-y-2.5">
                {item.body_is_binary || item.body_truncated ? (
                  <AlertBanner
                    variant="info"
                    title={
                      item.body_is_binary
                        ? `Binary payload (${formatBytes(item.body_size_bytes ?? 0)})`
                        : `Large payload truncated (${formatBytes(item.body_size_bytes ?? 0)})`
                    }
                    description="Headers and path remain editable. Original request bytes are preserved untouched unless you type replacement content below."
                  />
                ) : null}
                <div className="flex items-center justify-between text-[11px] text-text-muted">
                  <span className="font-mono tabular-nums">
                    {formatBytes(encodeUtf8Bytes(reqBody).length)}
                  </span>
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => tryPrettify(reqBody, setReqBody, () => setReqBodyTouched(true))}
                  >
                    <SparkleIcon size={12} />
                    Prettify JSON
                  </Button>
                </div>
                <CodeInput
                  language="json"
                  value={reqBody}
                  onChange={(v) => {
                    setReqBody(v);
                    setReqBodyTouched(true);
                  }}
                  minHeight="180px"
                  maxHeight="340px"
                />
              </div>
            ) : reqTab === "headers" ? (
              <KeyValueInput
                value={reqHeaders}
                onChange={setReqHeaders}
                keyPlaceholder="Header"
                valuePlaceholder="Value"
                addLabel="Add header"
              />
            ) : reqTab === "query" ? (
              <KeyValueInput
                value={queryParams}
                onChange={handleQueryParamsChange}
                keyPlaceholder="param"
                valuePlaceholder="value"
                addLabel="Add query param"
              />
            ) : (
              <div className="space-y-4">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="text-[11px] font-medium text-text-muted">Quick faults:</span>
                  {FAULT_PRESETS.map((preset) => (
                    <Button
                      key={preset.label}
                      size="xs"
                      variant="outline"
                      onClick={() => {
                        setRespStatus(preset.status);
                        setRespBody(preset.body);
                        setRespHeaders([{ key: "content-type", value: "application/json" }]);
                      }}
                    >
                      {preset.label}
                    </Button>
                  ))}
                </div>
                <div className="max-w-[160px]">
                  <NumberInput
                    label="Status Code"
                    min={100}
                    max={599}
                    value={respStatus}
                    onChange={setRespStatus}
                  />
                </div>
                <KeyValueInput
                  label="Response Headers"
                  value={respHeaders}
                  onChange={setRespHeaders}
                  keyPlaceholder="content-type"
                  valuePlaceholder="application/json"
                  addLabel="Add header"
                />
                <CodeInput
                  label="Response Body"
                  language="json"
                  value={respBody}
                  onChange={setRespBody}
                  minHeight="140px"
                  maxHeight="260px"
                />
              </div>
            )}
          </>
        ) : phase === "response" ? (
          <>
            <div className="flex flex-wrap items-end gap-3">
              <div className="w-32">
                <NumberInput
                  label="HTTP Status"
                  min={100}
                  max={599}
                  value={respStatus}
                  onChange={setRespStatus}
                />
              </div>
              <div className="w-28">
                <NumberInput
                  label="Delay (ms)"
                  min={0}
                  max={60000}
                  placeholder="0"
                  value={delayMs}
                  onChange={setDelayMs}
                />
              </div>
              <div className="flex flex-wrap items-center gap-1 pb-1">
                {QUICK_STATUS_CODES.map((code) => (
                  <button
                    key={code}
                    type="button"
                    onClick={() => setRespStatus(code)}
                    className={cn(
                      "rounded-md px-2 py-1 font-mono text-[11px] transition-colors",
                      respStatus === code
                        ? "bg-surface-active font-semibold text-text-heading"
                        : "bg-card-nested text-text-secondary hover:bg-surface-hover hover:text-text-heading",
                    )}
                  >
                    {code}
                  </button>
                ))}
              </div>
            </div>

            <UnderlineTabs
              value={resTab}
              onValueChange={(v) => setResTab(v as typeof resTab)}
              items={[
                { id: "body", label: "Response Body" },
                { id: "headers", label: "Response Headers", count: respHeaders.length },
                { id: "request", label: "Original Request" },
              ]}
            />

            {resTab === "body" ? (
              <div className="space-y-2.5">
                {item.response_body_is_binary || item.response_body_truncated ? (
                  <AlertBanner
                    variant="info"
                    title={
                      item.response_body_is_binary
                        ? `Binary response (${formatBytes(item.response_body_size_bytes ?? 0)})`
                        : `Large response truncated (${formatBytes(item.response_body_size_bytes ?? 0)})`
                    }
                    description="Status and headers remain editable. Original response bytes are preserved untouched unless you type replacement content below."
                  />
                ) : null}
                <div className="flex items-center justify-between text-[11px] text-text-muted">
                  <span className="font-mono tabular-nums">
                    Content-Length: {formatBytes(encodeUtf8Bytes(respBody).length)}
                  </span>
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => tryPrettify(respBody, setRespBody, () => setRespBodyTouched(true))}
                  >
                    <SparkleIcon size={12} />
                    Prettify JSON
                  </Button>
                </div>
                <CodeInput
                  language="json"
                  value={respBody}
                  onChange={(v) => {
                    setRespBody(v);
                    setRespBodyTouched(true);
                  }}
                  minHeight="200px"
                  maxHeight="360px"
                />
              </div>
            ) : resTab === "headers" ? (
              <KeyValueInput
                value={respHeaders}
                onChange={setRespHeaders}
                keyPlaceholder="Header"
                valuePlaceholder="Value"
                addLabel="Add header"
              />
            ) : (
              <div className="space-y-3 rounded-xl bg-card-nested p-4 text-xs">
                <div className="flex items-center gap-2 font-mono font-medium text-text-heading">
                  <MethodBadge method={item.method} />
                  <span className="truncate">{item.path}</span>
                </div>
                {item.headers.length > 0 ? (
                  <div className="divide-y divide-border-subtle rounded-lg bg-surface-recessed px-3 py-1 font-mono text-[11px]">
                    {item.headers.map(([k, v], idx) => (
                      <div key={`${k}-${idx}`} className="flex gap-2 py-1">
                        <span className="shrink-0 text-text-muted">{k}:</span>
                        <span className="truncate text-text-heading">{v}</span>
                      </div>
                    ))}
                  </div>
                ) : null}
                {initialReqBody ? (
                  <pre className="selectable max-h-48 overflow-auto rounded-lg bg-surface-recessed p-3 font-mono text-[11px] text-text-heading">
                    {initialReqBody}
                  </pre>
                ) : null}
              </div>
            )}
          </>
        ) : (
          /* WebSocket Message Editor */
          <div className="space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl bg-card-nested px-4 py-3 text-xs">
              <div className="flex items-center gap-2">
                <CodeIcon size={15} weight="duotone" className="text-text-muted" />
                <span className="font-medium text-text-heading">
                  {item.ws_direction === "client_to_server"
                    ? "Client → Server"
                    : "Server → Client"}
                </span>
                <Badge variant="outline" className="font-mono text-[10.5px] uppercase">
                  {item.ws_opcode ?? "text"}
                </Badge>
                {item.ws_seq ? (
                  <span className="font-mono text-[11px] text-text-muted">#{item.ws_seq}</span>
                ) : null}
              </div>
              <div className="w-28">
                <NumberInput
                  min={0}
                  max={60000}
                  placeholder="Delay ms"
                  value={delayMs}
                  onChange={setDelayMs}
                />
              </div>
            </div>

            {item.body_is_binary ? (
              <AlertBanner
                variant="info"
                title={`Binary WebSocket frame (${formatBytes(item.body_size_bytes ?? 0)})`}
                description="Send as-is, drop this single frame, or close the socket."
              />
            ) : (
              <div className="space-y-2">
                <div className="flex items-center justify-between text-[11px] text-text-muted">
                  <span className="font-mono tabular-nums">
                    {formatBytes(encodeUtf8Bytes(wsBody).length)}
                  </span>
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => tryPrettify(wsBody, setWsBody, () => setWsBodyTouched(true))}
                  >
                    <SparkleIcon size={12} />
                    Prettify JSON
                  </Button>
                </div>
                <CodeInput
                  language="json"
                  value={wsBody}
                  onChange={(v) => {
                    setWsBody(v);
                    setWsBodyTouched(true);
                  }}
                  minHeight="200px"
                  maxHeight="360px"
                />
              </div>
            )}
          </div>
        )}
      </div>

      {/* Action Footer */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border-subtle px-5 py-3">
        <div className="flex items-center gap-2">
          {phase === "websocket" ? (
            <>
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                className="text-destructive hover:bg-destructive-soft hover:text-destructive"
                onClick={() =>
                  void resolve({ action: "abort", reason: "Socket closed" }, "WebSocket closed")
                }
              >
                <XCircleIcon size={14} />
                Close Socket
              </Button>
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                onClick={() =>
                  void resolve({ action: "drop_ws_frame" }, "WebSocket frame dropped")
                }
              >
                <ProhibitIcon size={14} />
                Drop Frame
              </Button>
            </>
          ) : (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              className="text-destructive hover:bg-destructive-soft hover:text-destructive"
              onClick={() =>
                void resolve(
                  { action: "abort", reason: "Dropped in Workbench" },
                  "Dropped at breakpoint",
                )
              }
            >
              <XCircleIcon size={14} />
              Drop
            </Button>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {phase === "response" ? (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => void handleSaveResponseAsMock()}
            >
              <BookmarkSimpleIcon size={14} />
              Save as Mock
            </Button>
          ) : null}

          {phase === "request" && reqTab !== "respond" ? (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => handlePrimaryAction(true)}
            >
              <ArrowRightIcon size={14} />
              Forward &amp; Break on Response
            </Button>
          ) : null}

          <Button size="sm" disabled={busy} onClick={() => handlePrimaryAction(false)}>
            <PlayIcon size={14} weight="fill" />
            {phase === "request"
              ? reqTab === "respond"
                ? "Send Custom Response"
                : "Forward"
              : phase === "response"
                ? "Send Response"
                : "Send Frame"}
          </Button>
        </div>
      </div>
    </div>
  );
}
