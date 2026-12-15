import { useMemo, useState } from "preact/hooks";
import { formatTime, tryFormatJson } from "../format";
import { CheckIcon, CopyIcon } from "../icons";
import type { SseEventRecord } from "../types";

function extractAiTokenText(events: SseEventRecord[]): string {
  const parts: string[] = [];
  for (const ev of events) {
    const raw = ev.data.trim();
    if (!raw || raw === "[DONE]") continue;
    try {
      const json = JSON.parse(raw) as Record<string, unknown>;
      const choices = json.choices as Array<{ delta?: { content?: string } }> | undefined;
      if (choices?.[0]?.delta?.content) {
        parts.push(choices[0].delta.content);
        continue;
      }
      const delta = json.delta as { text?: string } | undefined;
      if (delta?.text) {
        parts.push(delta.text);
        continue;
      }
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
  const [copied, setCopied] = useState(false);
  const assembledAiText = useMemo(() => extractAiTokenText(events), [events]);

  const copyAssembled = () => {
    void navigator.clipboard?.writeText(assembledAiText).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    });
  };

  if (events.length === 0) {
    return (
      <p class="rounded-xl bg-card-nested px-4 py-4 text-xs text-text-muted">
        No Server-Sent Events captured yet. Streaming events appear live as chunks arrive.
      </p>
    );
  }

  return (
    <div class="space-y-3.5">
      {assembledAiText.length > 0 && (
        <section class="space-y-2 rounded-2xl bg-brand-accent-soft p-4">
          <div class="flex items-center justify-between gap-2 text-xs">
            <span class="font-semibold text-text-heading">Assembled AI Stream Output</span>
            <div class="flex items-center gap-2">
              <span class="font-mono text-[11px] text-text-secondary tabular-nums">
                {events.length} chunks
              </span>
              <button
                type="button"
                onClick={copyAssembled}
                class="inline-flex h-6 items-center gap-1 rounded-lg bg-card px-2 text-[11px] font-medium text-text-heading transition-colors hover:bg-surface-hover"
              >
                {copied ? (
                  <CheckIcon class="size-3 text-success" />
                ) : (
                  <CopyIcon class="size-3 text-text-secondary" />
                )}
                <span>{copied ? "Copied" : "Copy"}</span>
              </button>
            </div>
          </div>
          <p class="whitespace-pre-wrap font-sans text-xs leading-relaxed text-text-heading">
            {assembledAiText}
          </p>
        </section>
      )}

      <div class="overflow-hidden rounded-2xl bg-card-nested">
        <div class="divide-y divide-border-subtle">
          {events.map((ev) => {
            const parsed = tryFormatJson(ev.data);
            return (
              <div key={ev.seq} class="space-y-2 px-4 py-3 text-xs">
                <div class="flex items-center justify-between gap-2 text-[11px]">
                  <div class="flex items-center gap-2">
                    <span class="font-mono text-text-muted">#{ev.seq}</span>
                    {ev.event && (
                      <span class="rounded-md bg-brand-accent-soft px-1.5 py-0.5 font-mono text-[10.5px] font-semibold text-foreground dark:text-brand-accent">
                        {ev.event}
                      </span>
                    )}
                    {ev.id && (
                      <span class="font-mono text-[10.5px] text-text-muted">id: {ev.id}</span>
                    )}
                  </div>
                  <span class="font-mono text-[10.5px] text-text-muted tabular-nums">
                    {formatTime(new Date(ev.timestamp_unix_ms).toISOString())}
                  </span>
                </div>
                <pre class="max-h-40 overflow-auto rounded-xl bg-surface-recessed p-2.5 font-mono text-[11px] leading-relaxed text-text-heading">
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
