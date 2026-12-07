import { useState } from "preact/hooks";
import { formatBytes, formatTime, tryFormatJson } from "../format";
import type { WsFrameRecord } from "../types";

export function WsTimeline({ frames }: { frames: WsFrameRecord[] }) {
  const [expandedSeq, setExpandedSeq] = useState<number | null>(null);

  if (frames.length === 0) {
    return (
      <p class="rounded-xl border border-border bg-background/60 px-3.5 py-4 text-xs text-muted-foreground">
        No WebSocket frames captured yet. Frames stream in real time over the inspector WebSocket.
      </p>
    );
  }

  return (
    <div class="overflow-hidden rounded-xl border border-border bg-background/60">
      <div class="divide-y divide-border">
        {frames.map((frame) => {
          const outbound = frame.direction === "client_to_server";
          const expanded = expandedSeq === frame.seq;
          const formatted = tryFormatJson(frame.payload_preview);
          return (
            <div key={frame.seq} class="px-3.5 py-2.5 text-xs">
              <button
                type="button"
                onClick={() => setExpandedSeq(expanded ? null : frame.seq)}
                class="flex w-full items-center justify-between gap-2 text-left"
              >
                <div class="flex min-w-0 items-center gap-2">
                  <span class="font-mono text-[10px] text-muted-foreground">#{frame.seq}</span>
                  <span
                    class={`rounded-md px-1.5 py-0.5 font-mono text-[10px] font-semibold ${
                      outbound
                        ? "bg-blue-500/15 text-blue-700 dark:text-blue-400"
                        : "bg-emerald-500/15 text-emerald-700 dark:text-emerald-400"
                    }`}
                  >
                    {outbound ? "C → S" : "S → C"}
                  </span>
                  <span class="rounded-md bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
                    {frame.opcode}
                  </span>
                  <span class="truncate font-mono text-foreground">{frame.payload_preview}</span>
                </div>
                <div class="flex shrink-0 items-center gap-2 font-mono text-[10px] text-muted-foreground tabular-nums">
                  <span>{formatBytes(frame.size_bytes)}</span>
                  <span>{formatTime(new Date(frame.timestamp_unix_ms).toISOString())}</span>
                </div>
              </button>
              {expanded && (
                <pre class="mt-2 max-h-64 overflow-auto rounded-lg border border-border bg-card p-2.5 font-mono text-[11px] leading-relaxed text-foreground">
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
