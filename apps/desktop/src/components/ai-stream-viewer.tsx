import { useMemo } from "react";
import { SparkleIcon } from "@phosphor-icons/react";
import type { SseEventRecord } from "@telpora/shared";
import { Badge, CopyButton } from "@telpora/ui";
import { formatUnixMs, tryPrettyJson } from "../lib/format";

function extractAiTokens(events: SseEventRecord[]): {
  assembled: string;
  model: string | null;
  tokenChunks: number;
} {
  const parts: string[] = [];
  let model: string | null = null;
  let tokenChunks = 0;

  for (const ev of events) {
    const raw = ev.data.trim();
    if (!raw || raw === "[DONE]") continue;
    try {
      const json = JSON.parse(raw) as Record<string, unknown>;
      if (!model && typeof json.model === "string") {
        model = json.model;
      }
      // OpenAI chat completions delta
      const choices = json.choices as Array<{ delta?: { content?: string } }> | undefined;
      if (choices?.[0]?.delta?.content) {
        parts.push(choices[0].delta.content);
        tokenChunks += 1;
        continue;
      }
      // Anthropic content_block_delta
      const delta = json.delta as { text?: string } | undefined;
      if (delta?.text) {
        parts.push(delta.text);
        tokenChunks += 1;
        continue;
      }
      // Gemini candidates text
      const candidates = json.candidates as
        | Array<{ content?: { parts?: Array<{ text?: string }> } }>
        | undefined;
      const gText = candidates?.[0]?.content?.parts?.[0]?.text;
      if (gText) {
        parts.push(gText);
        tokenChunks += 1;
      }
    } catch {
      // non-JSON SSE event
    }
  }

  return { assembled: parts.join(""), model, tokenChunks };
}

export function AiStreamViewer({ events }: { events: SseEventRecord[] }) {
  const { assembled, model, tokenChunks } = useMemo(() => extractAiTokens(events), [events]);

  if (events.length === 0) {
    return (
      <p className="rounded-xl bg-card-nested px-4 py-6 text-center text-xs text-text-secondary">
        No Server-Sent Events captured yet. Streaming chunks appear live as they arrive.
      </p>
    );
  }

  return (
    <div className="space-y-3">
      {assembled.length > 0 ? (
        <div className="rounded-2xl bg-brand-accent-soft p-4">
          <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-xs font-semibold text-text-heading">
              <SparkleIcon
                size={15}
                weight="duotone"
                className="text-foreground dark:text-brand-accent"
              />
              <span>Assembled Response</span>
              {model ? (
                <Badge variant="secondary" className="font-mono text-[10.5px]">
                  {model}
                </Badge>
              ) : null}
              <span className="font-mono text-[11px] font-normal text-text-secondary tabular-nums">
                {tokenChunks} chunks
              </span>
            </div>
            <CopyButton value={assembled} size="xs" />
          </div>
          <p className="selectable whitespace-pre-wrap text-xs leading-relaxed text-text-heading">
            {assembled}
          </p>
        </div>
      ) : null}

      <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
        {events.map((ev) => {
          const pretty = tryPrettyJson(ev.data);
          return (
            <div key={ev.seq} className="space-y-1.5 px-4 py-3 text-xs">
              <div className="flex items-center justify-between gap-2 text-[11px]">
                <div className="flex items-center gap-2">
                  <span className="font-mono text-text-muted tabular-nums">#{ev.seq}</span>
                  {ev.event ? (
                    <Badge variant="outline" className="font-mono text-[10px]">
                      {ev.event}
                    </Badge>
                  ) : null}
                  {ev.id ? (
                    <span className="font-mono text-[10.5px] text-text-muted">id: {ev.id}</span>
                  ) : null}
                </div>
                <span className="font-mono text-[10.5px] text-text-hint tabular-nums">
                  {formatUnixMs(ev.timestamp_unix_ms)}
                </span>
              </div>
              <pre className="selectable max-h-40 overflow-auto rounded-lg bg-surface-recessed p-2.5 font-mono text-[11px] leading-relaxed text-text-heading">
                <code>{pretty.isJson ? pretty.formatted : ev.data}</code>
              </pre>
            </div>
          );
        })}
      </div>
    </div>
  );
}
