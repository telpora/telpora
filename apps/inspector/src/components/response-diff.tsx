import { useEffect, useState } from "preact/hooks";
import { diffRequests } from "../api";
import { formatDuration, statusBadgeClass } from "../format";
import type { CapturedRequest, EntryDiffResult } from "../types";

interface ResponseDiffProps {
  requests: CapturedRequest[];
  initialLeftId: string | null;
  initialRightId: string | null;
}

export function ResponseDiff({
  requests,
  initialLeftId,
  initialRightId,
}: ResponseDiffProps) {
  const [leftId, setLeftId] = useState(initialLeftId ?? requests[0]?.id ?? "");
  const [rightId, setRightId] = useState(
    initialRightId ?? requests[1]?.id ?? requests[0]?.id ?? "",
  );
  const [result, setResult] = useState<EntryDiffResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    if (initialLeftId) setLeftId(initialLeftId);
  }, [initialLeftId]);

  useEffect(() => {
    if (initialRightId) setRightId(initialRightId);
  }, [initialRightId]);

  useEffect(() => {
    if (!leftId || !rightId) {
      setResult(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    void diffRequests(leftId, rightId)
      .then((res) => {
        if (!cancelled) setResult(res);
      })
      .catch((err) => {
        if (!cancelled) setError((err as Error).message || "Failed to compute diff");
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [leftId, rightId]);

  if (requests.length < 2) {
    return (
      <div class="flex h-full flex-col items-center justify-center gap-2 p-8 text-center">
        <p class="text-sm font-medium text-foreground">Need at least two captured requests to diff</p>
        <p class="max-w-xs text-xs text-muted-foreground">
          Replay a request or capture two requests to inspect header and line-by-line body changes.
        </p>
      </div>
    );
  }

  return (
    <div class="flex h-full flex-col overflow-hidden">
      <div class="grid grid-cols-1 gap-3 border-b border-border p-4 md:grid-cols-2">
        <div class="space-y-1">
          <label class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
            Baseline (Left)
          </label>
          <select
            value={leftId}
            onChange={(e) => setLeftId((e.target as HTMLSelectElement).value)}
            class="w-full rounded-lg border border-border bg-input px-2.5 py-1.5 font-mono text-xs text-foreground"
          >
            {requests.map((r) => (
              <option key={r.id} value={r.id}>
                {r.method} {r.path} [{r.status}] ({formatDuration(r.durationMs)})
              </option>
            ))}
          </select>
        </div>

        <div class="space-y-1">
          <label class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
            Comparison (Right)
          </label>
          <select
            value={rightId}
            onChange={(e) => setRightId((e.target as HTMLSelectElement).value)}
            class="w-full rounded-lg border border-border bg-input px-2.5 py-1.5 font-mono text-xs text-foreground"
          >
            {requests.map((r) => (
              <option key={r.id} value={r.id}>
                {r.method} {r.path} [{r.status}] ({formatDuration(r.durationMs)})
              </option>
            ))}
          </select>
        </div>
      </div>

      <div class="flex-1 space-y-5 overflow-y-auto p-4">
        {loading && <p class="text-xs text-muted-foreground">Computing diff…</p>}
        {error && <p class="text-xs text-destructive">{error}</p>}

        {result && (
          <>
            <div class="flex flex-wrap items-center gap-3 rounded-xl border border-border bg-background/60 px-3.5 py-2.5 font-mono text-xs">
              <span>
                Status:{" "}
                <span class={`rounded px-1.5 py-0.5 ${statusBadgeClass(result.left_status)}`}>
                  {result.left_status}
                </span>{" "}
                →{" "}
                <span class={`rounded px-1.5 py-0.5 ${statusBadgeClass(result.right_status)}`}>
                  {result.right_status}
                </span>
              </span>
              <span class="text-muted-foreground">·</span>
              <span>
                Latency delta:{" "}
                <strong class={result.duration_delta_ms > 0 ? "text-amber-500" : "text-emerald-500"}>
                  {result.duration_delta_ms >= 0 ? "+" : ""}
                  {result.duration_delta_ms}ms
                </strong>
              </span>
            </div>

            <section class="space-y-2">
              <h3 class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
                Response Header Diff
              </h3>
              <div class="overflow-hidden rounded-xl border border-border bg-background/60">
                <table class="w-full border-collapse text-left font-mono text-xs">
                  <tbody class="divide-y divide-border">
                    {result.response_headers
                      .filter((h) => h.kind !== "unchanged")
                      .map((h) => (
                        <tr key={h.name}>
                          <td class="w-44 px-3 py-1.5 font-medium text-muted-foreground">{h.name}</td>
                          <td class="px-3 py-1.5 text-red-600 dark:text-red-400">{h.left ?? "—"}</td>
                          <td class="px-3 py-1.5 text-emerald-600 dark:text-emerald-400">
                            {h.right ?? "—"}
                          </td>
                        </tr>
                      ))}
                    {result.response_headers.every((h) => h.kind === "unchanged") && (
                      <tr>
                        <td class="px-3 py-2 text-muted-foreground" colSpan={3}>
                          All response headers are identical.
                        </td>
                      </tr>
                    )}
                  </tbody>
                </table>
              </div>
            </section>

            <section class="space-y-2">
              <h3 class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
                Response Body Diff
              </h3>
              <pre class="max-h-[400px] overflow-auto rounded-xl border border-border bg-background p-3 font-mono text-xs leading-relaxed">
                {result.response_body_lines.map((line, idx) => (
                  <div
                    key={idx}
                    class={
                      line.kind === "added"
                        ? "bg-emerald-500/12 text-emerald-700 dark:text-emerald-400"
                        : line.kind === "removed"
                          ? "bg-red-500/12 text-red-700 dark:text-red-400"
                          : "text-foreground/80"
                    }
                  >
                    <span class="mr-2 select-none opacity-60">
                      {line.kind === "added" ? "+" : line.kind === "removed" ? "-" : " "}
                    </span>
                    {line.text}
                  </div>
                ))}
              </pre>
            </section>
          </>
        )}
      </div>
    </div>
  );
}
