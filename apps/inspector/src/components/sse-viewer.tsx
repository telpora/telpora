import { useMemo } from "preact/hooks";
import { formatTime, tryFormatJson } from "../format";
import type { SseEventRecord } from "../types";

function extractAiTokenText(events: SseEventRecord[]): string {
  const parts: string[] = [];
  for (const ev of events) {
    const raw = ev.data.trim();
    if (!raw || raw === "[DONE]") continue;
    try {
      const json = JSON.parse(raw) as Record<string, unknown>;
      // OpenAI chat completions delta
      const choices = json.choices as Array<{ delta?: { content?: string } }> | undefined;
      if (choices?.[0]?.delta?.content) {
        parts.push(choices[0].delta.content);
        continue;
      }
      // Anthropic content_block_delta
      const delta = json.delta as { text?: string } | undefined;
      if (delta?.text) {
        parts.push(delta.text);
        continue;
      }
      // Gemini candidates text
      const candidates = json.candidates as
        | Array<{ content?: { parts?: Array<{ text?: string }> } }>
        | undefined;
      const gText = candidates?.[0]?.content?.parts?.[0]?.text;
      if (gText) {
        parts.push(gText);
      }
    } catch {
      // non-JSON SSE payload
    }
  }
  return parts.join("");
}

export function SseViewer({ events }: { events: SseEventRecord[] }) {
  const assembledAiText = useMemo(() => extractAiTokenText(events), [events]);

  if (events.length === 0) {
    return (
      <p class="rounded-xl border border-border bg-background/60 px-3.5 py-4 text-xs text-muted-foreground">
        No Server-Sent Events captured yet. Streaming events appear live as chunks arrive.
      </p>
    );
  }

  return (
    <div class="space-y-3">
      {assembledAiText.length > 0 && (
        <section class="rounded-xl border border-violet-500/30 bg-violet-500/8 p-3.5">
          <div class="mb-1.5 flex items-center justify-between text-[11px] font-semibold text-violet-700 dark:text-violet-300">
            <span>Assembled AI Stream Output</span>
            <span class="font-mono text-[10px] opacity-80">{events.length} chunks</span>
          </div>
          <p class="whitespace-pre-wrap font-sans text-xs leading-relaxed text-foreground">
            {assembledAiText}
          </p>
        </section>
      )}

      <div class="overflow-hidden rounded-xl border border-border bg-background/60">
        <div class="divide-y divide-border">
          {events.map((ev) => {
            const parsed = tryFormatJson(ev.data);
            return (
              <div key={ev.seq} class="space-y-1.5 px-3.5 py-2.5 text-xs">
                <div class="flex items-center justify-between gap-2 text-[11px]">
                  <div class="flex items-center gap-2">
                    <span class="font-mono text-muted-foreground">#{ev.seq}</span>
                    {ev.event && (
                      <span class="rounded-md bg-[var(--brand-accent-soft)] px-1.5 py-0.5 font-mono text-[10px] font-semibold text-foreground dark:text-[var(--brand-accent)]">
                        {ev.event}
                      </span>
                    )}
                    {ev.id && (
                      <span class="font-mono text-[10px] text-muted-foreground">id: {ev.id}</span>
                    )}
                  </div>
                  <span class="font-mono text-[10px] text-muted-foreground tabular-nums">
                    {formatTime(new Date(ev.timestamp_unix_ms).toISOString())}
                  </span>
                </div>
                <pre class="max-h-40 overflow-auto rounded-lg border border-border bg-card p-2 font-mono text-[11px] leading-relaxed text-foreground">
                  <code>{parsed.isJson ? parsed.formatted : ev.data}</code>
                </pre>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
