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
        <div class="flex size-11 items-center justify-center rounded-xl bg-muted text-muted-foreground">
          <TerminalIcon class="size-5" />
        </div>
        <div class="space-y-1">
          <p class="text-sm font-medium text-foreground">
            {totalCount === 0 ? "Waiting for requests" : "No matching requests"}
          </p>
          <p class="max-w-[260px] text-xs leading-relaxed text-muted-foreground">
            {totalCount === 0
              ? "HTTP, WebSocket, and SSE traffic forwarded through your Telpora daemon appears here in real time."
              : "Adjust your search query or scope/method/status filters to see captured requests."}
          </p>
        </div>
      </div>
    );
  }

  return (
    <div class="divide-y divide-border overflow-y-auto" role="listbox" aria-label="Captured requests">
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
            class={`group flex w-full flex-col gap-1.5 px-3.5 py-2.5 text-left transition-colors focus:outline-none ${
              selected ? "bg-[var(--brand-accent-soft)]" : "hover:bg-accent/70"
            }`}
          >
            <div class="flex items-center justify-between gap-2">
              <div class="flex min-w-0 items-center gap-1.5">
                <span
                  class={`inline-flex shrink-0 items-center rounded-md px-1.5 py-0.5 font-mono text-[10px] font-semibold tracking-wide ${methodBadgeClass(req.method)}`}
                >
                  {req.method}
                </span>
                {req.kind === "web_socket" && (
                  <span class="shrink-0 rounded-md bg-blue-500/15 px-1.5 py-0.5 font-mono text-[9px] font-bold text-blue-700 dark:text-blue-400">
                    WS
                  </span>
                )}
                {req.kind === "sse" && (
                  <span class="shrink-0 rounded-md bg-violet-500/15 px-1.5 py-0.5 font-mono text-[9px] font-bold text-violet-700 dark:text-violet-300">
                    SSE
                  </span>
                )}
                {req.mocked && (
                  <span class="shrink-0 rounded-md bg-amber-500/15 px-1.5 py-0.5 font-mono text-[9px] font-bold text-amber-700 dark:text-amber-400">
                    MOCK
                  </span>
                )}
                <span class="truncate font-mono text-xs font-medium text-foreground">
                  {fullPath}
                </span>
              </div>
              <span
                class={`inline-flex shrink-0 items-center rounded-md px-1.5 py-0.5 font-mono text-[11px] font-semibold tabular-nums ${statusBadgeClass(req.status)}`}
              >
                {req.status || "—"}
              </span>
            </div>

            <div class="flex items-center justify-between gap-2 text-[11px] text-muted-foreground">
              <div class="flex min-w-0 items-center gap-1.5">
                {req.webhook && <WebhookBadge webhook={req.webhook} compact />}
                {req.replayedFrom && (
                  <span class="rounded-full bg-muted px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground">
                    replayed
                  </span>
                )}
                {req.kind === "web_socket" && req.wsFrames.length > 0 && (
                  <span class="font-mono text-[10px] text-muted-foreground">
                    {req.wsFrames.length} frames
                  </span>
                )}
                {req.kind === "sse" && req.sseEvents.length > 0 && (
                  <span class="font-mono text-[10px] text-muted-foreground">
                    {req.sseEvents.length} events
                  </span>
                )}
              </div>
              <div class="flex shrink-0 items-center gap-2 font-mono text-[10px] tabular-nums">
                <span>{formatDuration(req.durationMs)}</span>
                <span class="opacity-60">·</span>
                <span>{formatTime(req.timestamp)}</span>
              </div>
            </div>
          </button>
        );
      })}
    </div>
  );
}
