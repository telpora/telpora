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
    request.requestHeaders.length > 0
      ? request.requestHeaders
      : [["content-type", "application/json"]],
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
      class="space-y-3.5 rounded-2xl bg-card-nested p-4"
    >
      <div class="flex items-center justify-between gap-2">
        <h3 class="text-xs font-semibold text-text-heading">Edit &amp; Replay Request</h3>
        <button
          type="button"
          aria-label="Close replay editor"
          onClick={onCancel}
          class="inline-flex size-7 items-center justify-center rounded-lg text-text-muted transition-colors hover:bg-surface-hover hover:text-text-heading"
        >
          <XIcon class="size-3.5" />
        </button>
      </div>

      <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-[115px_1fr]">
        <label class="space-y-1">
          <span class="text-[11px] font-medium text-text-secondary">Method</span>
          <select
            value={method}
            onChange={(e) => setMethod((e.target as HTMLSelectElement).value)}
            class="h-9 w-full rounded-xl bg-input px-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
          >
            {HTTP_METHODS.map((m) => (
              <option key={m} value={m}>
                {m}
              </option>
            ))}
          </select>
        </label>
        <label class="space-y-1">
          <span class="text-[11px] font-medium text-text-secondary">Path</span>
          <input
            type="text"
            value={path}
            onInput={(e) => setPath((e.target as HTMLInputElement).value)}
            placeholder="/webhooks/stripe"
            class="h-9 w-full rounded-xl bg-input px-3 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
          />
        </label>
      </div>

      <label class="block space-y-1">
        <span class="text-[11px] font-medium text-text-secondary">
          Target Base URL (optional — uses tunnel's local target by default)
        </span>
        <input
          type="text"
          value={targetBaseUrl}
          onInput={(e) => setTargetBaseUrl((e.target as HTMLInputElement).value)}
          placeholder="http://127.0.0.1:3000"
          class="h-9 w-full rounded-xl bg-input px-3 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
        />
      </label>

      <div class="space-y-2">
        <div class="flex items-center justify-between">
          <span class="text-[11px] font-medium text-text-secondary">Headers</span>
          <button
            type="button"
            onClick={addHeader}
            class="inline-flex h-7 items-center gap-1 rounded-lg bg-card px-2.5 text-[11px] font-medium text-text-heading transition-colors hover:bg-surface-hover"
          >
            <PlusIcon class="size-3" /> Add Header
          </button>
        </div>
        <div class="max-h-36 space-y-1.5 overflow-y-auto">
          {headers.map(([k, v], idx) => (
            <div key={idx} class="grid grid-cols-[1fr_1.4fr_32px] gap-1.5">
              <input
                type="text"
                value={k}
                placeholder="Header name"
                onInput={(e) => updateHeader(idx, 0, (e.target as HTMLInputElement).value)}
                class="h-8 rounded-lg bg-input px-2.5 font-mono text-[11px] text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              />
              <input
                type="text"
                value={v}
                placeholder="Value"
                onInput={(e) => updateHeader(idx, 1, (e.target as HTMLInputElement).value)}
                class="h-8 rounded-lg bg-input px-2.5 font-mono text-[11px] text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              />
              <button
                type="button"
                aria-label="Remove header"
                onClick={() => removeHeader(idx)}
                class="inline-flex h-8 items-center justify-center rounded-lg bg-card text-text-muted transition-colors hover:bg-surface-hover hover:text-destructive"
              >
                <XIcon class="size-3" />
              </button>
            </div>
          ))}
        </div>
      </div>

      <label class="block space-y-1">
        <span class="text-[11px] font-medium text-text-secondary">Request Body</span>
        <textarea
          rows={5}
          value={body}
          onInput={(e) => setBody((e.target as HTMLTextAreaElement).value)}
          class="w-full rounded-xl bg-input p-3 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
        />
      </label>

      <div class="flex items-center justify-end gap-2 pt-1">
        <button
          type="button"
          onClick={onCancel}
          class="h-8 rounded-xl bg-card px-3.5 text-xs font-medium text-text-secondary transition-colors hover:bg-surface-hover hover:text-text-heading"
        >
          Cancel
        </button>
        <button
          type="submit"
          disabled={submitting}
          class="inline-flex h-8 items-center gap-1.5 rounded-xl bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-opacity hover:opacity-90 disabled:opacity-50"
        >
          <ReplayIcon class={`size-3.5 ${submitting ? "animate-spin" : ""}`} />
          <span>{submitting ? "Sending…" : "Send Modified Replay"}</span>
        </button>
      </div>
    </form>
  );
}
