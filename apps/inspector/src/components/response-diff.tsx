import { useEffect, useMemo, useState } from "preact/hooks";
import { diffRequests } from "../api";
import { formatDuration, methodBadgeClass, statusBadgeClass } from "../format";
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
  const [onlyChanged, setOnlyChanged] = useState(false);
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

  const leftReq = useMemo(() => requests.find((r) => r.id === leftId) ?? null, [requests, leftId]);
  const rightReq = useMemo(() => requests.find((r) => r.id === rightId) ?? null, [requests, rightId]);

  const requestHeaderDiffs = useMemo(() => {
    if (!leftReq || !rightReq) return [];
    const lMap = new Map(leftReq.requestHeaders.map(([k, v]) => [k.toLowerCase(), v]));
    const rMap = new Map(rightReq.requestHeaders.map(([k, v]) => [k.toLowerCase(), v]));
    const keys = Array.from(new Set([...lMap.keys(), ...rMap.keys()])).sort();
    return keys
      .map((name) => ({
        name,
        left: lMap.get(name) ?? null,
        right: rMap.get(name) ?? null,
      }))
      .filter((row) => row.left !== row.right);
  }, [leftReq, rightReq]);

  const visibleBodyLines = useMemo(() => {
    if (!result) return [];
    if (!onlyChanged) return result.response_body_lines;
    return result.response_body_lines.filter((line) => line.kind !== "unchanged");
  }, [result, onlyChanged]);

  if (requests.length < 2) {
    return (
      <div class="flex h-full flex-col items-center justify-center gap-2 p-8 text-center">
        <p class="text-sm font-medium text-text-heading">
          Need at least two captured requests to diff
        </p>
        <p class="max-w-xs text-xs leading-relaxed text-text-secondary">
          Replay a request or capture two requests to compare request headers, response headers,
          and line-by-line body changes.
        </p>
      </div>
    );
  }

  return (
    <div class="flex h-full flex-col overflow-hidden">
      <div class="grid grid-cols-1 gap-3 border-b border-border-subtle p-4 md:grid-cols-2">
        <label class="space-y-1">
          <span class="text-[11px] font-semibold tracking-wider text-text-muted uppercase">
            Baseline (Left)
          </span>
          <select
            value={leftId}
            onChange={(e) => setLeftId((e.target as HTMLSelectElement).value)}
            class="h-9 w-full rounded-xl bg-input px-3 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
          >
            {requests.map((r) => (
              <option key={r.id} value={r.id}>
                {r.method} {r.path} [{r.status}] ({formatDuration(r.durationMs)})
              </option>
            ))}
          </select>
        </label>

        <label class="space-y-1">
          <span class="text-[11px] font-semibold tracking-wider text-text-muted uppercase">
            Comparison (Right)
          </span>
          <select
            value={rightId}
            onChange={(e) => setRightId((e.target as HTMLSelectElement).value)}
            class="h-9 w-full rounded-xl bg-input px-3 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
          >
            {requests.map((r) => (
              <option key={r.id} value={r.id}>
                {r.method} {r.path} [{r.status}] ({formatDuration(r.durationMs)})
              </option>
            ))}
          </select>
        </label>
      </div>

      <div class="flex-1 space-y-5 overflow-y-auto p-5">
        {loading && <p class="text-xs text-text-secondary">Computing diff…</p>}
        {error && <p class="text-xs text-destructive">{error}</p>}

        {result && (
          <>
            <div class="flex flex-wrap items-center justify-between gap-3 rounded-2xl bg-card-nested px-4 py-3 font-mono text-xs">
              <div class="flex flex-wrap items-center gap-3">
                <span>
                  Status:{" "}
                  <span class={`rounded-md px-1.5 py-0.5 font-semibold ${statusBadgeClass(result.left_status)}`}>
                    {result.left_status}
                  </span>{" "}
                  →{" "}
                  <span class={`rounded-md px-1.5 py-0.5 font-semibold ${statusBadgeClass(result.right_status)}`}>
                    {result.right_status}
                  </span>
                </span>
                <span class="text-text-hint">·</span>
                <span>
                  Latency delta:{" "}
                  <strong
                    class={
                      result.duration_delta_ms > 0
                        ? "text-warning"
                        : "text-success"
                    }
                  >
                    {result.duration_delta_ms >= 0 ? "+" : ""}
                    {result.duration_delta_ms}ms
                  </strong>
                </span>
              </div>

              {leftReq && rightReq && (leftReq.method !== rightReq.method || leftReq.path !== rightReq.path) && (
                <div class="flex items-center gap-1.5 text-[11px]">
                  <span class={`rounded px-1.5 py-0.5 font-semibold ${methodBadgeClass(leftReq.method)}`}>
                    {leftReq.method}
                  </span>
                  <span class="text-text-muted">{leftReq.path}</span>
                  <span>→</span>
                  <span class={`rounded px-1.5 py-0.5 font-semibold ${methodBadgeClass(rightReq.method)}`}>
                    {rightReq.method}
                  </span>
                  <span class="text-text-heading">{rightReq.path}</span>
                </div>
              )}
            </div>

            {requestHeaderDiffs.length > 0 && (
              <section class="space-y-2">
                <h3 class="text-[11px] font-semibold tracking-wider text-text-muted uppercase">
                  Request Header Diff ({requestHeaderDiffs.length})
                </h3>
                <div class="overflow-hidden rounded-xl bg-card-nested">
                  <table class="w-full border-collapse text-left font-mono text-xs">
                    <tbody class="divide-y divide-border-subtle">
                      {requestHeaderDiffs.map((h) => (
                        <tr key={h.name}>
                          <td class="w-44 px-3.5 py-2 font-medium text-text-secondary">{h.name}</td>
                          <td class="break-all px-3.5 py-2 text-destructive">{h.left ?? "—"}</td>
                          <td class="break-all px-3.5 py-2 text-success">{h.right ?? "—"}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </section>
            )}

            <section class="space-y-2">
              <h3 class="text-[11px] font-semibold tracking-wider text-text-muted uppercase">
                Response Header Diff
              </h3>
              <div class="overflow-hidden rounded-xl bg-card-nested">
                <table class="w-full border-collapse text-left font-mono text-xs">
                  <tbody class="divide-y divide-border-subtle">
                    {result.response_headers
                      .filter((h) => h.kind !== "unchanged")
                      .map((h) => (
                        <tr key={h.name}>
                          <td class="w-44 px-3.5 py-2 font-medium text-text-secondary">{h.name}</td>
                          <td class="break-all px-3.5 py-2 text-destructive">{h.left ?? "—"}</td>
                          <td class="break-all px-3.5 py-2 text-success">{h.right ?? "—"}</td>
                        </tr>
                      ))}
                    {result.response_headers.every((h) => h.kind === "unchanged") && (
                      <tr>
                        <td class="px-4 py-3 text-text-muted" colSpan={3}>
                          All response headers are identical.
                        </td>
                      </tr>
                    )}
                  </tbody>
                </table>
              </div>
            </section>

            <section class="space-y-2">
              <div class="flex items-center justify-between gap-2">
                <h3 class="text-[11px] font-semibold tracking-wider text-text-muted uppercase">
                  Response Body Diff
                </h3>
                <button
                  type="button"
                  onClick={() => setOnlyChanged((v) => !v)}
                  class={`rounded-lg px-2.5 py-1 text-[11px] font-medium transition-colors ${
                    onlyChanged
                      ? "bg-primary text-primary-foreground"
                      : "bg-surface-recessed text-text-secondary hover:text-text-heading"
                  }`}
                >
                  {onlyChanged ? "Showing changed lines" : "Only changed"}
                </button>
              </div>
              <pre class="max-h-[420px] overflow-auto rounded-xl bg-surface-recessed p-3.5 font-mono text-xs leading-relaxed">
                {visibleBodyLines.length === 0 ? (
                  <span class="text-text-muted">Response bodies are identical.</span>
                ) : (
                  visibleBodyLines.map((line, idx) => (
                    <div
                      key={idx}
                      class={`px-1.5 ${
                        line.kind === "added"
                          ? "bg-success-soft text-success"
                          : line.kind === "removed"
                            ? "bg-destructive-soft text-destructive"
                            : "text-text-body"
                      }`}
                    >
                      <span class="mr-2 select-none opacity-60">
                        {line.kind === "added" ? "+" : line.kind === "removed" ? "-" : " "}
                      </span>
                      {line.text}
                    </div>
                  ))
                )}
              </pre>
            </section>
          </>
        )}
      </div>
    </div>
  );
}
