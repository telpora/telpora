import { useEffect, useMemo, useState } from "preact/hooks";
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
import type { CapturedRequest, ExportFormat, HeaderEntry } from "../types";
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
      class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-secondary/70 px-2.5 py-1 text-xs font-medium text-foreground transition-colors hover:bg-accent"
    >
      {copied ? (
        <CheckIcon class="size-3.5 text-success" />
      ) : (
        <CopyIcon class="size-3.5 text-muted-foreground" />
      )}
      <span>{copied ? "Copied" : label}</span>
    </button>
  );
}

function HeadersTable({ headers }: { headers: HeaderEntry[] }) {
  if (headers.length === 0) {
    return (
      <p class="rounded-xl border border-border bg-background/60 px-3.5 py-3 text-xs text-muted-foreground">
        No headers captured.
      </p>
    );
  }

  return (
    <div class="overflow-hidden rounded-xl border border-border bg-background/60">
      <table class="w-full border-collapse text-left font-mono text-xs">
        <tbody class="divide-y divide-border">
          {headers.map(([key, value], idx) => (
            <tr key={`${key}-${idx}`} class="hover:bg-accent/40">
              <td class="w-48 shrink-0 px-3.5 py-2 align-top font-medium text-muted-foreground">
                {key}
              </td>
              <td class="break-all px-3.5 py-2 align-top text-foreground">{value}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function BodyViewer({ body, size }: { body: string; size: number }) {
  const [mode, setMode] = useState<BodyMode>("pretty");
  const { isJson, formatted } = useMemo(() => tryFormatJson(body), [body]);
  const display = mode === "pretty" && isJson ? formatted : body;

  if (!body) {
    return (
      <p class="rounded-xl border border-border bg-background/60 px-3.5 py-3 text-xs text-muted-foreground">
        Empty body ({formatBytes(size)}).
      </p>
    );
  }

  return (
    <div class="space-y-2">
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="text-xs font-medium text-muted-foreground">
            {isJson ? "JSON" : "Payload"} · {formatBytes(size || body.length)}
          </span>
          {isJson && (
            <div class="inline-flex rounded-lg border border-border bg-background p-0.5 text-[11px]">
              <button
                type="button"
                onClick={() => setMode("pretty")}
                class={`rounded-md px-2 py-0.5 font-medium transition-colors ${
                  mode === "pretty"
                    ? "bg-card text-foreground shadow-xs"
                    : "text-muted-foreground hover:text-foreground"
                }`}
              >
                Pretty
              </button>
              <button
                type="button"
                onClick={() => setMode("raw")}
                class={`rounded-md px-2 py-0.5 font-medium transition-colors ${
                  mode === "raw"
                    ? "bg-card text-foreground shadow-xs"
                    : "text-muted-foreground hover:text-foreground"
                }`}
              >
                Raw
              </button>
            </div>
          )}
        </div>
        <CopyButton text={display} label="Copy body" />
      </div>

      <pre class="max-h-[420px] overflow-auto rounded-xl border border-border bg-background p-3.5 font-mono text-xs leading-relaxed text-foreground">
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

  if (!request) {
    return (
      <div class="flex h-full flex-col items-center justify-center gap-2 px-6 text-center">
        <p class="text-sm font-medium text-foreground">Select a request to inspect</p>
        <p class="max-w-xs text-xs text-muted-foreground">
          Inspect decoded webhook &amp; AI metadata, WebSocket frames, SSE streams, diff responses,
          export in 7 formats, and edit or replay requests to localhost.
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
      <div class="flex flex-wrap items-start justify-between gap-3 border-b border-border px-5 py-4">
        <div class="min-w-0 flex-1 space-y-1.5">
          <div class="flex flex-wrap items-center gap-2">
            <span
              class={`inline-flex items-center rounded-md px-2 py-0.5 font-mono text-xs font-semibold ${methodBadgeClass(request.method)}`}
            >
              {request.method}
            </span>
            <h2 class="truncate font-mono text-sm font-semibold text-foreground" title={fullPath}>
              {fullPath}
            </h2>
          </div>

          <div class="flex flex-wrap items-center gap-2.5 text-xs text-muted-foreground">
            <span
              class={`inline-flex items-center rounded-md px-1.5 py-0.5 font-mono text-[11px] font-semibold tabular-nums ${statusBadgeClass(request.status)}`}
            >
              {request.status || "—"}
            </span>
            <span class="font-mono tabular-nums">{formatDuration(request.durationMs)}</span>
            <span class="opacity-50">·</span>
            <span class="font-mono tabular-nums">{formatTime(request.timestamp)}</span>
            {request.scopeKey && (
              <>
                <span class="opacity-50">·</span>
                <span class="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px]">
                  {request.scopeKey}
                </span>
              </>
            )}
          </div>
        </div>

        <div class="flex shrink-0 flex-wrap items-center gap-1.5">
          {/* 7-Format Export Menu */}
          <div class="relative">
            <button
              type="button"
              onClick={() => setExportOpen((v) => !v)}
              class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-secondary/70 px-2.5 py-1.5 text-xs font-medium text-foreground transition-colors hover:bg-accent"
            >
              <CopyIcon class="size-3.5 text-muted-foreground" />
              <span>Export</span>
              <ChevronDownIcon class="size-3 text-muted-foreground" />
            </button>

            {exportOpen && (
              <div class="absolute right-0 z-20 mt-1.5 w-52 overflow-hidden rounded-xl border border-border bg-popover p-1 shadow-lg">
                {EXPORT_OPTIONS.map((opt) => (
                  <button
                    key={opt.format}
                    type="button"
                    onClick={() => void handleExport(opt.format, opt.label)}
                    class="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-xs text-popover-foreground hover:bg-accent"
                  >
                    <span>{opt.label}</span>
                    {opt.hint && (
                      <span class="rounded bg-emerald-500/15 px-1.5 py-0.5 text-[10px] font-medium text-emerald-700 dark:text-emerald-400">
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
            class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-background px-2.5 py-1.5 text-xs font-medium text-foreground transition-colors hover:bg-accent"
          >
            <DiffIcon class="size-3.5 text-muted-foreground" />
            <span>Diff</span>
          </button>

          <button
            type="button"
            onClick={() => setEditing((v) => !v)}
            class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-background px-2.5 py-1.5 text-xs font-medium text-foreground transition-colors hover:bg-accent"
          >
            <EditIcon class="size-3.5 text-muted-foreground" />
            <span>Edit</span>
          </button>

          <button
            type="button"
            disabled={replaying}
            onClick={() => onReplay(request.id)}
            class="inline-flex items-center gap-1.5 rounded-lg bg-primary px-3 py-1.5 text-xs font-semibold text-primary-foreground transition-opacity hover:opacity-90 disabled:opacity-50"
          >
            <ReplayIcon class={`size-3.5 ${replaying ? "animate-spin" : ""}`} />
            <span>{replaying ? "Replaying…" : "Replay"}</span>
          </button>
        </div>
      </div>

      {(replayMessage || exportFeedback) && (
        <div class="border-b border-border bg-[var(--brand-accent-soft)] px-5 py-2 text-xs font-medium text-foreground">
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
            class={`rounded-xl border p-3.5 ${
              isAiDecoder(request.webhook)
                ? "border-violet-500/35 bg-violet-500/8"
                : "border-[var(--brand-accent)]/35 bg-[var(--brand-accent-soft)]"
            }`}
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex items-center gap-2">
                <span
                  class={`inline-flex size-6 items-center justify-center rounded-lg ${
                    isAiDecoder(request.webhook)
                      ? "bg-violet-500 text-white"
                      : "bg-[var(--brand-accent)] text-[var(--brand-accent-foreground)]"
                  }`}
                >
                  {isAiDecoder(request.webhook) ? (
                    <SparklesIcon class="size-3.5" />
                  ) : (
                    <BoltIcon class="size-3.5" />
                  )}
                </span>
                <div>
                  <div class="flex items-center gap-2">
                    <span class="text-xs font-semibold text-foreground">
                      {request.webhook.provider}{" "}
                      {isAiDecoder(request.webhook) ? "AI / Agent Protocol" : "Webhook"}
                    </span>
                    {request.webhook.eventType && (
                      <span class="rounded-md bg-card/80 px-1.5 py-0.5 font-mono text-[11px] text-foreground">
                        {request.webhook.eventType}
                      </span>
                    )}
                  </div>
                  {request.webhook.summary && (
                    <p class="mt-0.5 text-xs text-muted-foreground">{request.webhook.summary}</p>
                  )}
                </div>
              </div>
              {typeof request.webhook.verified === "boolean" && (
                <span
                  class={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                    request.webhook.verified
                      ? "bg-emerald-500/15 text-emerald-700 dark:text-emerald-400"
                      : "bg-amber-500/15 text-amber-700 dark:text-amber-400"
                  }`}
                >
                  {request.webhook.verified ? "Signature verified" : "Unverified"}
                </span>
              )}
            </div>

            {request.webhook.fields && Object.keys(request.webhook.fields).length > 0 && (
              <dl class="mt-3 grid grid-cols-1 gap-x-4 gap-y-1.5 border-t border-border/60 pt-2.5 sm:grid-cols-2">
                {Object.entries(request.webhook.fields).map(([k, v]) => (
                  <div key={k} class="flex items-baseline gap-2 text-xs">
                    <dt class="shrink-0 font-mono text-muted-foreground">{k}:</dt>
                    <dd class="truncate font-mono text-foreground">{v}</dd>
                  </div>
                ))}
              </dl>
            )}
          </section>
        )}

        {/* Request / Response / WS / SSE tabs */}
        <div class="flex items-center justify-between border-b border-border pb-2">
          <div class="inline-flex rounded-xl bg-muted p-1" role="tablist">
            {(
              [
                { id: "request", label: "Request" },
                { id: "response", label: "Response" },
                ...(hasWs ? [{ id: "ws", label: `WS Frames (${request.wsFrames.length})` }] : []),
                ...(hasSse ? [{ id: "sse", label: `SSE (${request.sseEvents.length})` }] : []),
              ] as Array<{ id: DetailTab; label: string }>
            ).map((t) => (
              <button
                key={t.id}
                type="button"
                role="tab"
                aria-selected={tab === t.id}
                onClick={() => setTab(t.id)}
                class={`rounded-lg px-3 py-1 text-xs font-medium transition-colors ${
                  tab === t.id
                    ? "bg-card text-foreground shadow-xs"
                    : "text-muted-foreground hover:text-foreground"
                }`}
              >
                {t.label}
              </button>
            ))}
          </div>

          {(tab === "request" || tab === "response") && (
            <span class="font-mono text-[11px] text-muted-foreground">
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
            <section class="space-y-2">
              <h3 class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
                {tab === "request" ? "Request Headers" : "Response Headers"}
              </h3>
              <HeadersTable headers={headers} />
            </section>

            <section class="space-y-2">
              <h3 class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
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
