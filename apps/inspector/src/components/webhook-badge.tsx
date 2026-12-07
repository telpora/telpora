import { BoltIcon, SparklesIcon } from "../icons";
import type { WebhookDecode } from "../types";

const AI_PROVIDERS = new Set(["openai", "anthropic", "gemini", "mcp", "a2a"]);

export function isAiDecoder(webhook: WebhookDecode): boolean {
  if (webhook.category === "ai") return true;
  return AI_PROVIDERS.has(webhook.provider.toLowerCase());
}

export function WebhookBadge({
  webhook,
  compact = false,
}: {
  webhook: WebhookDecode;
  compact?: boolean;
}) {
  const ai = isAiDecoder(webhook);

  return (
    <span
      class={`inline-flex items-center gap-1 truncate rounded-full border px-2 py-0.5 text-[10px] font-medium ${
        ai
          ? "border-violet-500/35 bg-violet-500/12 text-violet-700 dark:text-violet-300"
          : "border-[var(--brand-accent)]/35 bg-[var(--brand-accent-soft)] text-foreground dark:text-[var(--brand-accent)]"
      } ${compact ? "max-w-[190px]" : ""}`}
    >
      {ai ? <SparklesIcon class="size-2.5 shrink-0" /> : <BoltIcon class="size-2.5 shrink-0" />}
      <span class="truncate">
        {webhook.provider}
        {webhook.eventType ? ` · ${webhook.eventType}` : ""}
      </span>
    </span>
  );
}
