import { formatDuration, formatTime, methodBadgeClass, statusBadgeClass } from "../format";
import { TerminalIcon } from "../icons";
import type { CapturedRequest } from "../types";
import { WebhookBadge } from "./webhook-badge";

interface RequestListProps {
  requests: CapturedRequest[];
  totalCount: number;
  selectedId: string | null;
  onSelect: (id: string) => void;
}

export function RequestList({
  requests,
  totalCount,
  selectedId,
  onSelect,
}: RequestListProps) {
  if (requests.length === 0) {
    return (
      <div class="flex h-full flex-col items-center justify-center gap-3 px-6 text-center">
        <div class="flex size-12 items-center justify-center rounded-2xl bg-card-nested text-text-muted">
          <TerminalIcon class="size-5" />
        </div>
        <div class="space-y-1">
          <p class="text-sm font-medium text-text-heading">
            {totalCount === 0 ? "Waiting for requests" : "No matching requests"}
          </p>
          <p class="max-w-[260px] text-xs leading-relaxed text-text-secondary">
            {totalCount === 0
              ? "HTTP, WebSocket, and SSE traffic forwarded through your active tunnels appears here in real time."
              : "Adjust your search query or filter pills to view captured requests."}
          </p>
        </div>
      </div>
    );
  }

  return (
    <div
      class="divide-y divide-border-subtle overflow-y-auto"
      role="listbox"
      aria-label="Captured requests"
    >
      {requests.map((req) => {
        const selected = req.id === selectedId;
        const fullPath = req.query ? `${req.path}?${req.query}` : req.path;

        return (
          <button
            key={req.id}
            type="button"
            role="option"
            aria-selected={selected}
            onClick={() => onSelect(req.id)}
            class={`group flex w-full flex-col gap-1.5 px-4 py-3 text-left transition-colors focus:outline-none ${
              selected ? "bg-surface-active" : "hover:bg-surface-hover"
            }`}
          >
            <div class="flex items-center justify-between gap-2">
              <div class="flex min-w-0 items-center gap-1.5">
                <span
                  class={`inline-flex shrink-0 items-center rounded-md px-1.5 py-0.5 font-mono text-[10.5px] font-semibold tracking-tight ${methodBadgeClass(req.method)}`}
                >
                  {req.method}
                </span>
                {req.kind === "web_socket" && (
                  <span class="shrink-0 rounded-md bg-info-soft px-1.5 py-0.5 font-mono text-[10px] font-semibold text-info">
                    WS
                  </span>
                )}
                {req.kind === "sse" && (
                  <span class="shrink-0 rounded-md bg-brand-accent-soft px-1.5 py-0.5 font-mono text-[10px] font-semibold text-foreground dark:text-brand-accent">
                    SSE
                  </span>
                )}
                {req.mocked && (
                  <span class="shrink-0 rounded-md bg-warning-soft px-1.5 py-0.5 font-mono text-[10px] font-semibold text-warning">
                    MOCK
                  </span>
                )}
                {req.intercepted && (
                  <span
                    title={req.breakpointRule ? `Breakpoint: ${req.breakpointRule}` : "Intercepted by breakpoint"}
                    class="shrink-0 rounded-md bg-info-soft px-1.5 py-0.5 font-mono text-[10px] font-semibold text-info"
                  >
                    INT
                  </span>
                )}
                <span class="truncate font-mono text-xs font-medium text-text-heading">
                  {fullPath}
                </span>
              </div>
              <span
                class={`inline-flex shrink-0 items-center rounded-md px-1.5 py-0.5 font-mono text-[11px] font-semibold tabular-nums ${statusBadgeClass(req.status)}`}
              >
                {req.status || "—"}
              </span>
            </div>

            <div class="flex items-center justify-between gap-2 text-[11px] text-text-secondary">
              <div class="flex min-w-0 items-center gap-1.5">
                {req.webhook && <WebhookBadge webhook={req.webhook} compact />}
                {req.replayedFrom && (
                  <span class="rounded-full bg-surface-recessed px-2 py-0.5 text-[10px] font-medium text-text-secondary">
                    replayed
                  </span>
                )}
                {req.kind === "web_socket" && req.wsFrames.length > 0 && (
                  <span class="font-mono text-[10.5px] text-text-muted">
                    {req.wsFrames.length} frames
                  </span>
                )}
                {req.kind === "sse" && req.sseEvents.length > 0 && (
                  <span class="font-mono text-[10.5px] text-text-muted">
                    {req.sseEvents.length} events
                  </span>
                )}
              </div>
              <div class="flex shrink-0 items-center gap-1.5 font-mono text-[10.5px] text-text-muted tabular-nums">
                <span>{formatDuration(req.durationMs)}</span>
                <span class="opacity-50">·</span>
                <span>{formatTime(req.timestamp)}</span>
              </div>
            </div>
          </button>
        );
      })}
    </div>
  );
}
