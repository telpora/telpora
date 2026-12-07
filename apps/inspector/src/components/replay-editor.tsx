import { useState } from "preact/hooks";
import { PlusIcon, ReplayIcon, XIcon } from "../icons";
import type { CapturedRequest, HeaderEntry } from "../types";

interface ReplayEditorProps {
  request: CapturedRequest;
  submitting: boolean;
  onCancel: () => void;
  onSubmit: (payload: {
    parentEntryId: string;
    targetBaseUrl: string;
    method: string;
    path: string;
    headers: HeaderEntry[];
    body: string;
  }) => void;
}

const HTTP_METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

export function ReplayEditor({
  request,
  submitting,
  onCancel,
  onSubmit,
}: ReplayEditorProps) {
  const fullPath = request.query ? `${request.path}?${request.query}` : request.path;
  const [method, setMethod] = useState(request.method);
  const [path, setPath] = useState(fullPath);
  const [targetBaseUrl, setTargetBaseUrl] = useState("");
  const [headers, setHeaders] = useState<HeaderEntry[]>(
    request.requestHeaders.length > 0 ? request.requestHeaders : [["content-type", "application/json"]],
  );
  const [body, setBody] = useState(request.requestBody);

  const updateHeader = (idx: number, col: 0 | 1, value: string) => {
    setHeaders((prev) =>
      prev.map((row, i) => (i === idx ? (col === 0 ? [value, row[1]] : [row[0], value]) : row)),
    );
  };

  const removeHeader = (idx: number) => {
    setHeaders((prev) => prev.filter((_, i) => i !== idx));
  };

  const addHeader = () => {
    setHeaders((prev) => [...prev, ["", ""]]);
  };

  const handleSubmit = (e: Event) => {
    e.preventDefault();
    const cleanedHeaders = headers.filter(([k]) => k.trim().length > 0);
    onSubmit({
      parentEntryId: request.id,
      targetBaseUrl: targetBaseUrl.trim(),
      method,
      path: path.trim() || "/",
      headers: cleanedHeaders,
      body,
    });
  };

  return (
    <form
      onSubmit={handleSubmit}
      class="space-y-3 rounded-xl border border-[var(--brand-accent)]/40 bg-background p-4"
    >
      <div class="flex items-center justify-between gap-2">
        <h3 class="text-xs font-semibold text-foreground">Edit &amp; Replay Request</h3>
        <button
          type="button"
          onClick={onCancel}
          class="inline-flex size-6 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <XIcon class="size-3.5" />
        </button>
      </div>

      <div class="grid grid-cols-1 gap-2 sm:grid-cols-[110px_1fr]">
        <select
          value={method}
          onChange={(e) => setMethod((e.target as HTMLSelectElement).value)}
          class="rounded-lg border border-border bg-input px-2.5 py-1.5 font-mono text-xs text-foreground"
        >
          {HTTP_METHODS.map((m) => (
            <option key={m} value={m}>
              {m}
            </option>
          ))}
        </select>
        <input
          type="text"
          value={path}
          onInput={(e) => setPath((e.target as HTMLInputElement).value)}
          placeholder="/webhooks/stripe"
          class="rounded-lg border border-border bg-input px-2.5 py-1.5 font-mono text-xs text-foreground"
        />
      </div>

      <div class="space-y-1">
        <label class="text-[11px] font-medium text-muted-foreground">
          Target Base URL (optional — uses active tunnel upstream by default)
        </label>
        <input
          type="text"
          value={targetBaseUrl}
          onInput={(e) => setTargetBaseUrl((e.target as HTMLInputElement).value)}
          placeholder="http://127.0.0.1:3000"
          class="w-full rounded-lg border border-border bg-input px-2.5 py-1.5 font-mono text-xs text-foreground"
        />
      </div>

      <div class="space-y-1.5">
        <div class="flex items-center justify-between">
          <span class="text-[11px] font-medium text-muted-foreground">Headers</span>
          <button
            type="button"
            onClick={addHeader}
            class="inline-flex items-center gap-1 rounded-md border border-border px-2 py-0.5 text-[11px] text-foreground hover:bg-accent"
          >
            <PlusIcon class="size-3" /> Add
          </button>
        </div>
        <div class="max-h-36 space-y-1.5 overflow-y-auto">
          {headers.map(([k, v], idx) => (
            <div key={idx} class="grid grid-cols-[1fr_1.4fr_28px] gap-1.5">
              <input
                type="text"
                value={k}
                placeholder="Header name"
                onInput={(e) => updateHeader(idx, 0, (e.target as HTMLInputElement).value)}
                class="rounded-md border border-border bg-input px-2 py-1 font-mono text-[11px] text-foreground"
              />
              <input
                type="text"
                value={v}
                placeholder="Value"
                onInput={(e) => updateHeader(idx, 1, (e.target as HTMLInputElement).value)}
                class="rounded-md border border-border bg-input px-2 py-1 font-mono text-[11px] text-foreground"
              />
              <button
                type="button"
                onClick={() => removeHeader(idx)}
                class="inline-flex items-center justify-center rounded-md border border-border text-muted-foreground hover:bg-accent hover:text-foreground"
              >
                <XIcon class="size-3" />
              </button>
            </div>
          ))}
        </div>
      </div>

      <div class="space-y-1">
        <label class="text-[11px] font-medium text-muted-foreground">Request Body</label>
        <textarea
          rows={5}
          value={body}
          onInput={(e) => setBody((e.target as HTMLTextAreaElement).value)}
          class="w-full rounded-lg border border-border bg-input p-2.5 font-mono text-xs text-foreground"
        />
      </div>

      <div class="flex items-center justify-end gap-2">
        <button
          type="button"
          onClick={onCancel}
          class="rounded-lg border border-border px-3 py-1.5 text-xs font-medium text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          Cancel
        </button>
        <button
          type="submit"
          disabled={submitting}
          class="inline-flex items-center gap-1.5 rounded-lg bg-primary px-3 py-1.5 text-xs font-semibold text-primary-foreground hover:opacity-90 disabled:opacity-50"
        >
          <ReplayIcon class={`size-3.5 ${submitting ? "animate-spin" : ""}`} />
          <span>{submitting ? "Sending…" : "Send Modified Replay"}</span>
        </button>
      </div>
    </form>
  );
}
