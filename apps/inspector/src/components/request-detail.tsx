import { useMemo, useState } from "preact/hooks";
import {
  buildCurl,
  formatBytes,
  formatDuration,
  formatTime,
  methodBadgeClass,
  statusBadgeClass,
  tryFormatJson,
} from "../format";
import { BoltIcon, CheckIcon, CopyIcon, ReplayIcon } from "../icons";
import type { CapturedRequest, HeaderEntry } from "../types";

interface RequestDetailProps {
  request: CapturedRequest | null;
  replaying: boolean;
  replayMessage: string | null;
  onReplay: (id: string) => void;
}

type DirectionTab = "request" | "response";
type BodyMode = "pretty" | "raw";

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
      {copied ? <CheckIcon class="size-3.5 text-success" /> : <CopyIcon class="size-3.5 text-muted-foreground" />}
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
}: RequestDetailProps) {
  const [tab, setTab] = useState<DirectionTab>("request");

  if (!request) {
    return (
      <div class="flex h-full flex-col items-center justify-center gap-2 px-6 text-center">
        <p class="text-sm font-medium text-foreground">Select a request to inspect</p>
        <p class="max-w-xs text-xs text-muted-foreground">
          Inspect decoded webhook metadata, headers, pretty-printed JSON payloads, and replay requests to localhost in one click.
        </p>
      </div>
    );
  }

  const fullPath = request.query ? `${request.path}?${request.query}` : request.path;
  const headers = tab === "request" ? request.requestHeaders : request.responseHeaders;
  const body = tab === "request" ? request.requestBody : request.responseBody;
  const size = tab === "request" ? request.requestSize : request.responseSize;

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
            <span class="opacity-50">·</span>
            <span class="font-mono text-[11px] opacity-80">{request.id}</span>
          </div>
        </div>

        <div class="flex shrink-0 items-center gap-2">
          <CopyButton text={buildCurl(request)} label="cURL" />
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

      {replayMessage && (
        <div class="border-b border-border bg-[var(--brand-accent-soft)] px-5 py-2 text-xs font-medium text-foreground">
          {replayMessage}
        </div>
      )}

      {/* Scrollable detail body */}
      <div class="flex-1 space-y-5 overflow-y-auto px-5 py-4">
        {/* Decoded webhook card */}
        {request.webhook && (
          <section class="rounded-xl border border-[var(--brand-accent)]/35 bg-[var(--brand-accent-soft)] p-3.5">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex items-center gap-2">
                <span class="inline-flex size-6 items-center justify-center rounded-lg bg-[var(--brand-accent)] text-[var(--brand-accent-foreground)]">
                  <BoltIcon class="size-3.5" />
                </span>
                <div>
                  <div class="flex items-center gap-2">
                    <span class="text-xs font-semibold text-foreground">
                      {request.webhook.provider} Webhook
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

        {/* Request / Response tabs */}
        <div class="flex items-center justify-between border-b border-border pb-2">
          <div class="inline-flex rounded-xl bg-muted p-1" role="tablist">
            {(["request", "response"] as const).map((t) => (
              <button
                key={t}
                type="button"
                role="tab"
                aria-selected={tab === t}
                onClick={() => setTab(t)}
                class={`rounded-lg px-3 py-1 text-xs font-medium capitalize transition-colors ${
                  tab === t
                    ? "bg-card text-foreground shadow-xs"
                    : "text-muted-foreground hover:text-foreground"
                }`}
              >
                {t}
              </button>
            ))}
          </div>

          <span class="font-mono text-[11px] text-muted-foreground">
            {headers.length} {headers.length === 1 ? "header" : "headers"} · {formatBytes(size)}
          </span>
        </div>

        {/* Headers */}
        <section class="space-y-2">
          <h3 class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
            {tab === "request" ? "Request Headers" : "Response Headers"}
          </h3>
          <HeadersTable headers={headers} />
        </section>

        {/* Body */}
        <section class="space-y-2">
          <h3 class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
            {tab === "request" ? "Request Body" : "Response Body"}
          </h3>
          <BodyViewer body={body} size={size} />
        </section>
      </div>
    </div>
  );
}
