import { useState } from "preact/hooks";
import { formatBytes, formatTime, tryFormatJson } from "../format";
import type { WsFrameRecord } from "../types";

export function WsTimeline({ frames }: { frames: WsFrameRecord[] }) {
  const [expandedSeq, setExpandedSeq] = useState<number | null>(null);

  if (frames.length === 0) {
    return (
      <p class="rounded-xl bg-card-nested px-4 py-4 text-xs text-text-muted">
        No WebSocket frames captured yet. Frames appear here in real time.
      </p>
    );
  }

  return (
    <div class="overflow-hidden rounded-2xl bg-card-nested">
      <div class="divide-y divide-border-subtle">
        {frames.map((frame) => {
          const outbound = frame.direction === "client_to_server";
          const expanded = expandedSeq === frame.seq;
          const formatted = tryFormatJson(frame.payload_preview);
          return (
            <div key={frame.seq} class="px-4 py-3 text-xs">
              <button
                type="button"
                onClick={() => setExpandedSeq(expanded ? null : frame.seq)}
                class="flex w-full items-center justify-between gap-2 text-left"
              >
                <div class="flex min-w-0 items-center gap-2">
                  <span class="font-mono text-[10.5px] text-text-muted">#{frame.seq}</span>
                  <span
                    class={`rounded-md px-1.5 py-0.5 font-mono text-[10.5px] font-semibold ${
                      outbound
                        ? "bg-info-soft text-info"
                        : "bg-success-soft text-success"
                    }`}
                  >
                    {outbound ? "C → S" : "S → C"}
                  </span>
                  <span class="rounded-md bg-surface-recessed px-1.5 py-0.5 font-mono text-[10.5px] text-text-secondary">
                    {frame.opcode}
                  </span>
                  <span class="truncate font-mono text-text-heading">
                    {frame.payload_preview}
                  </span>
                </div>
                <div class="flex shrink-0 items-center gap-2 font-mono text-[10.5px] text-text-muted tabular-nums">
                  <span>{formatBytes(frame.size_bytes)}</span>
                  <span>{formatTime(new Date(frame.timestamp_unix_ms).toISOString())}</span>
                </div>
              </button>
              {expanded && (
                <pre class="mt-2.5 max-h-64 overflow-auto rounded-xl bg-surface-recessed p-3 font-mono text-[11px] leading-relaxed text-text-heading">
                  <code>{formatted.isJson ? formatted.formatted : frame.payload_preview}</code>
                </pre>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
