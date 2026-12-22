import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { exportRequest, type ReplayModifiedInput } from "../api";
import {
  formatBytes,
  formatDuration,
  formatTime,
  methodBadgeClass,
  statusBadgeClass,
  tryFormatJson,
} from "../format";
import {
  BoltIcon,
  CheckIcon,
  ChevronDownIcon,
  CopyIcon,
  DiffIcon,
  EditIcon,
  ReplayIcon,
  SparklesIcon,
} from "../icons";
import type {
  CapturedRequest,
  ExportFormat,
  HeaderEntry,
  ProxyRewriteRecord,
} from "../types";
import { ReplayEditor } from "./replay-editor";
import { SseViewer } from "./sse-viewer";
import { isAiDecoder } from "./webhook-badge";
import { WsTimeline } from "./ws-timeline";

interface RequestDetailProps {
  request: CapturedRequest | null;
  replaying: boolean;
  replayMessage: string | null;
  onReplay: (id: string) => void;
  onReplayModified: (payload: ReplayModifiedInput) => Promise<void>;
  onCompare: (id: string) => void;
}

type DetailTab = "request" | "response" | "ws" | "sse";
type BodyMode = "pretty" | "raw";

const EXPORT_OPTIONS: Array<{ format: ExportFormat; label: string; hint?: string }> = [
  { format: "curl", label: "cURL" },
  { format: "httpie", label: "HTTPie" },
  { format: "fetch", label: "JavaScript fetch()" },
  { format: "har", label: "HAR (JSON)" },
  { format: "pest", label: "Laravel Pest test" },
  { format: "reqwest", label: "Rust reqwest" },
  { format: "ai_markdown", label: "Copy for AI", hint: "Redacted" },
];

function CopyButton({ text, label = "Copy" }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false);

  const handleCopy = () => {
    void navigator.clipboard?.writeText(text).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    });
  };

  return (
    <button
      type="button"
      onClick={handleCopy}
      class="inline-flex h-7 items-center gap-1.5 rounded-lg bg-surface-recessed px-2.5 text-xs font-medium text-text-heading transition-colors hover:bg-surface-hover"
    >
      {copied ? (
        <CheckIcon class="size-3.5 text-success" />
      ) : (
        <CopyIcon class="size-3.5 text-text-secondary" />
      )}
      <span>{copied ? "Copied" : label}</span>
    </button>
  );
}

function HeadersTable({ headers }: { headers: HeaderEntry[] }) {
  if (headers.length === 0) {
    return (
      <p class="rounded-xl bg-card-nested px-4 py-3 text-xs text-text-muted">
        No headers captured.
      </p>
    );
  }

  return (
    <div class="overflow-hidden rounded-xl bg-card-nested">
      <table class="w-full border-collapse text-left font-mono text-xs">
        <tbody class="divide-y divide-border-subtle">
          {headers.map(([key, value], idx) => (
            <tr key={`${key}-${idx}`} class="transition-colors hover:bg-surface-hover">
              <td class="w-48 shrink-0 px-3.5 py-2 align-top font-medium text-text-secondary">
                {key}
              </td>
              <td class="break-all px-3.5 py-2 align-top text-text-heading">{value}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function ProxyRewritesPanel({ rewrites }: { rewrites: ProxyRewriteRecord[] }) {
  if (rewrites.length === 0) return null;
  return (
    <section class="space-y-2">
      <div class="flex items-center justify-between">
        <h3 class="text-[11px] font-semibold tracking-wider text-text-muted uppercase">
          Proxy Rewrites ({rewrites.length})
        </h3>
        <span class="text-[11px] text-text-muted">Original → Rewritten</span>
      </div>
      <div class="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested font-mono text-xs">
        {rewrites.map((rw, idx) => (
          <div key={`${rw.name}-${idx}`} class="space-y-1 px-3.5 py-2.5">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <span class="font-medium text-text-heading">
                {rw.target === "body" ? `Body: ${rw.name}` : rw.name}
              </span>
              <span class="rounded-md bg-surface-recessed px-1.5 py-0.5 font-sans text-[10.5px] text-text-secondary">
                {rw.reason}
              </span>
            </div>
            {rw.original != null && (
              <div class="break-all text-text-muted line-through">− {rw.original}</div>
            )}
            {rw.rewritten != null ? (
              <div class="break-all text-success">+ {rw.rewritten}</div>
            ) : (
              <div class="text-[11px] text-warning italic">(removed)</div>
            )}
          </div>
        ))}
      </div>
    </section>
  );
}

function BodyViewer({ body, size }: { body: string; size: number }) {
  const [mode, setMode] = useState<BodyMode>("pretty");
  const { isJson, formatted } = useMemo(() => tryFormatJson(body), [body]);
  const display = mode === "pretty" && isJson ? formatted : body;

  if (!body) {
    return (
      <p class="rounded-xl bg-card-nested px-4 py-3 text-xs text-text-muted">
        Empty body ({formatBytes(size)}).
      </p>
    );
  }

  return (
    <div class="space-y-2.5">
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="text-xs font-medium text-text-secondary">
            {isJson ? "JSON" : "Payload"} · {formatBytes(size || body.length)}
          </span>
          {isJson && (
            <div class="inline-flex items-center gap-0.5 rounded-lg bg-surface-recessed p-0.5 text-[11px]">
              <button
                type="button"
                onClick={() => setMode("pretty")}
                class={`rounded-md px-2 py-0.5 font-medium transition-colors ${
                  mode === "pretty"
                    ? "bg-card text-text-heading shadow-xs"
                    : "text-text-secondary hover:text-text-heading"
                }`}
              >
                Pretty
              </button>
              <button
                type="button"
                onClick={() => setMode("raw")}
                class={`rounded-md px-2 py-0.5 font-medium transition-colors ${
                  mode === "raw"
                    ? "bg-card text-text-heading shadow-xs"
                    : "text-text-secondary hover:text-text-heading"
                }`}
              >
                Raw
              </button>
            </div>
          )}
        </div>
        <CopyButton text={display} label="Copy body" />
      </div>

      <pre class="max-h-[420px] overflow-auto rounded-xl bg-surface-recessed p-4 font-mono text-xs leading-relaxed text-text-heading">
        <code>{display}</code>
      </pre>
    </div>
  );
}

export function RequestDetail({
  request,
  replaying,
  replayMessage,
  onReplay,
  onReplayModified,
  onCompare,
}: RequestDetailProps) {
  const [tab, setTab] = useState<DetailTab>("request");
  const [editing, setEditing] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [exportFeedback, setExportFeedback] = useState<string | null>(null);
  const exportMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setEditing(false);
    setExportOpen(false);
    if (request?.kind === "web_socket" && request.wsFrames.length > 0) {
      setTab("ws");
    } else if (request?.kind === "sse" && request.sseEvents.length > 0) {
      setTab("sse");
    } else {
      setTab("request");
    }
  }, [request?.id]);

  // Dismiss Export popover on outside click or Escape key
  useEffect(() => {
    if (!exportOpen) return;
    const onPointerDown = (e: MouseEvent) => {
      if (exportMenuRef.current && !exportMenuRef.current.contains(e.target as Node)) {
        setExportOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setExportOpen(false);
    };
    document.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [exportOpen]);

  if (!request) {
    return (
      <div class="flex h-full flex-col items-center justify-center gap-2 px-6 text-center">
        <p class="text-sm font-medium text-text-heading">Select a request to inspect</p>
        <p class="max-w-xs text-xs leading-relaxed text-text-secondary">
          Inspect decoded webhook &amp; AI protocol metadata, WebSocket frames, SSE streams, diff
          responses, export in 7 formats, and replay requests to localhost.
        </p>
      </div>
    );
  }

  const fullPath = request.query ? `${request.path}?${request.query}` : request.path;
  const headers = tab === "request" ? request.requestHeaders : request.responseHeaders;
  const body = tab === "request" ? request.requestBody : request.responseBody;
  const size = tab === "request" ? request.requestSize : request.responseSize;
  const hasWs = request.kind === "web_socket" || request.wsFrames.length > 0;
  const hasSse = request.kind === "sse" || request.sseEvents.length > 0;

  const handleExport = async (format: ExportFormat, label: string) => {
    setExportOpen(false);
    try {
      const res = await exportRequest(request.id, format);
      await navigator.clipboard?.writeText(res.body);
      setExportFeedback(`Copied ${label} to clipboard`);
      window.setTimeout(() => setExportFeedback(null), 2200);
    } catch (err) {
      setExportFeedback((err as Error).message || "Export failed");
      window.setTimeout(() => setExportFeedback(null), 3000);
    }
  };

  return (
    <div class="flex h-full flex-col overflow-hidden">
      {/* Detail header */}
      <div class="flex flex-wrap items-start justify-between gap-3 border-b border-border-subtle px-5 py-4">
        <div class="min-w-0 flex-1 space-y-1.5">
          <div class="flex flex-wrap items-center gap-2">
            <span
              class={`inline-flex items-center rounded-md px-2 py-0.5 font-mono text-xs font-semibold ${methodBadgeClass(request.method)}`}
            >
              {request.method}
            </span>
            <h2 class="truncate font-mono text-sm font-semibold text-text-heading" title={fullPath}>
              {fullPath}
            </h2>
          </div>

          <div class="flex flex-wrap items-center gap-2 text-xs text-text-secondary">
            <span
              class={`inline-flex items-center rounded-md px-1.5 py-0.5 font-mono text-[11px] font-semibold tabular-nums ${statusBadgeClass(request.status)}`}
            >
              {request.status || "—"}
            </span>
            <span class="font-mono tabular-nums">{formatDuration(request.durationMs)}</span>
            <span class="opacity-40">·</span>
            <span class="font-mono tabular-nums">{formatTime(request.timestamp)}</span>
          </div>
        </div>

        <div class="flex shrink-0 flex-wrap items-center gap-1.5">
          {/* 7-Format Export Menu */}
          <div class="relative" ref={exportMenuRef}>
            <button
              type="button"
              aria-haspopup="menu"
              aria-expanded={exportOpen}
              onClick={() => setExportOpen((v) => !v)}
              class="inline-flex h-8 items-center gap-1.5 rounded-xl bg-surface-recessed px-3 text-xs font-medium text-text-heading transition-colors hover:bg-surface-hover"
            >
              <CopyIcon class="size-3.5 text-text-secondary" />
              <span>Export</span>
              <ChevronDownIcon class="size-3 text-text-secondary" />
            </button>

            {exportOpen && (
              <div
                role="menu"
                class="absolute right-0 z-30 mt-1.5 w-52 overflow-hidden rounded-2xl border border-border bg-popover p-1.5 shadow-lg"
              >
                {EXPORT_OPTIONS.map((opt) => (
                  <button
                    key={opt.format}
                    type="button"
                    role="menuitem"
                    onClick={() => void handleExport(opt.format, opt.label)}
                    class="flex w-full items-center justify-between rounded-xl px-2.5 py-1.5 text-left text-xs text-popover-foreground transition-colors hover:bg-surface-hover"
                  >
                    <span>{opt.label}</span>
                    {opt.hint && (
                      <span class="rounded-md bg-success-soft px-1.5 py-0.5 text-[10px] font-medium text-success">
                        {opt.hint}
                      </span>
                    )}
                  </button>
                ))}
              </div>
            )}
          </div>

          <button
            type="button"
            onClick={() => onCompare(request.id)}
            title="Compare with another request"
            class="inline-flex h-8 items-center gap-1.5 rounded-xl bg-surface-recessed px-3 text-xs font-medium text-text-heading transition-colors hover:bg-surface-hover"
          >
            <DiffIcon class="size-3.5 text-text-secondary" />
            <span>Diff</span>
          </button>

          <button
            type="button"
            onClick={() => setEditing((v) => !v)}
            class={`inline-flex h-8 items-center gap-1.5 rounded-xl px-3 text-xs font-medium transition-colors ${
              editing
                ? "bg-surface-active text-text-heading"
                : "bg-surface-recessed text-text-heading hover:bg-surface-hover"
            }`}
          >
            <EditIcon class="size-3.5 text-text-secondary" />
            <span>Edit</span>
          </button>

          <button
            type="button"
            disabled={replaying}
            onClick={() => onReplay(request.id)}
            class="inline-flex h-8 items-center gap-1.5 rounded-xl bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-opacity hover:opacity-90 disabled:opacity-50"
          >
            <ReplayIcon class={`size-3.5 ${replaying ? "animate-spin" : ""}`} />
            <span>{replaying ? "Replaying…" : "Replay"}</span>
          </button>
        </div>
      </div>

      {(replayMessage || exportFeedback) && (
        <div class="border-b border-border-subtle bg-brand-accent-soft px-5 py-2 text-xs font-medium text-text-heading">
          {exportFeedback ?? replayMessage}
        </div>
      )}

      {/* Scrollable detail body */}
      <div class="flex-1 space-y-5 overflow-y-auto px-5 py-4">
        {editing && (
          <ReplayEditor
            request={request}
            submitting={replaying}
            onCancel={() => setEditing(false)}
            onSubmit={(payload) => {
              void onReplayModified(payload).then(() => setEditing(false));
            }}
          />
        )}

        {/* Decoded webhook / AI protocol card */}
        {request.webhook && (
          <section
            class={`rounded-2xl p-4 ${
              isAiDecoder(request.webhook) ? "bg-info-soft" : "bg-brand-accent-soft"
            }`}
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex items-center gap-2.5">
                <span
                  class={`inline-flex size-7 items-center justify-center rounded-xl ${
                    isAiDecoder(request.webhook)
                      ? "bg-info text-white"
                      : "bg-brand-accent text-brand-accent-foreground"
                  }`}
                >
                  {isAiDecoder(request.webhook) ? (
                    <SparklesIcon class="size-3.5" />
                  ) : (
                    <BoltIcon class="size-3.5" />
                  )}
                </span>
                <div>
                  <div class="flex flex-wrap items-center gap-2">
                    <span class="text-xs font-semibold text-text-heading">
                      {request.webhook.provider}{" "}
                      {isAiDecoder(request.webhook) ? "AI / Agent Protocol" : "Webhook"}
                    </span>
                    {request.webhook.eventType && (
                      <span class="rounded-md bg-card px-1.5 py-0.5 font-mono text-[11px] text-text-heading">
                        {request.webhook.eventType}
                      </span>
                    )}
                  </div>
                  {request.webhook.summary && (
                    <p class="mt-0.5 text-xs text-text-secondary">{request.webhook.summary}</p>
                  )}
                </div>
              </div>
              {typeof request.webhook.verified === "boolean" && (
                <span
                  class={`rounded-full px-2.5 py-0.5 text-[11px] font-medium ${
                    request.webhook.verified
                      ? "bg-success-soft text-success"
                      : "bg-warning-soft text-warning"
                  }`}
                >
                  {request.webhook.verified ? "Signature verified" : "Unverified"}
                </span>
              )}
            </div>

            {request.webhook.fields && Object.keys(request.webhook.fields).length > 0 && (
              <dl class="mt-3 grid grid-cols-1 gap-x-4 gap-y-1.5 border-t border-border-subtle pt-3 sm:grid-cols-2">
                {Object.entries(request.webhook.fields).map(([k, v]) => (
                  <div key={k} class="flex items-baseline gap-2 text-xs">
                    <dt class="shrink-0 font-mono text-text-secondary">{k}:</dt>
                    <dd class="truncate font-mono text-text-heading">{v}</dd>
                  </div>
                ))}
              </dl>
            )}
          </section>
        )}

        {/* Underline Tabs */}
        <div class="flex items-center justify-between border-b border-border-subtle">
          <div class="flex items-center gap-1" role="tablist">
            {(
              [
                { id: "request", label: "Request" },
                { id: "response", label: "Response" },
                ...(hasWs ? [{ id: "ws", label: `WS Frames (${request.wsFrames.length})` }] : []),
                ...(hasSse ? [{ id: "sse", label: `SSE (${request.sseEvents.length})` }] : []),
              ] as Array<{ id: DetailTab; label: string }>
            ).map((t) => {
              const active = tab === t.id;
              return (
                <button
                  key={t.id}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  onClick={() => setTab(t.id)}
                  class={`relative px-3 pt-1 pb-2.5 text-xs font-medium transition-colors ${
                    active ? "text-text-heading" : "text-text-secondary hover:text-text-title"
                  }`}
                >
                  {t.label}
                  {active && (
                    <span class="absolute inset-x-2.5 bottom-0 h-0.5 rounded-full bg-foreground dark:bg-brand-accent" />
                  )}
                </button>
              );
            })}
          </div>

          {(tab === "request" || tab === "response") && (
            <span class="pb-2 font-mono text-[11px] text-text-muted tabular-nums">
              {headers.length} {headers.length === 1 ? "header" : "headers"} · {formatBytes(size)}
            </span>
          )}
        </div>

        {tab === "ws" ? (
          <WsTimeline frames={request.wsFrames} />
        ) : tab === "sse" ? (
          <SseViewer events={request.sseEvents} />
        ) : (
          <>
            <ProxyRewritesPanel
              rewrites={request.proxyRewrites.filter((rw) => rw.phase === tab)}
            />

            <section class="space-y-2">
              <h3 class="text-[11px] font-semibold tracking-wider text-text-muted uppercase">
                {tab === "request" ? "Request Headers" : "Response Headers"}
              </h3>
              <HeadersTable headers={headers} />
            </section>

            <section class="space-y-2">
              <h3 class="text-[11px] font-semibold tracking-wider text-text-muted uppercase">
                {tab === "request" ? "Request Body" : "Response Body"}
              </h3>
              <BodyViewer body={body} size={size} />
            </section>
          </>
        )}
      </div>
    </div>
  );
}
