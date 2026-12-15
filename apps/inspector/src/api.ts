import {
  encodeBytes,
  normalizeRequest,
  normalizeRequestsResponse,
  type BreakpointResolution,
  type BreakpointRule,
  type CapturedRequest,
  type EntryDiffResult,
  type ExportFormat,
  type HeaderEntry,
  type InspectorEvent,
  type MockRule,
  type PausedRequest,
  type TrafficStats,
} from "./types";

const API_BASE = "/_inspector/api";

export interface ReplayResult {
  status?: number;
  id?: string;
  entry?: CapturedRequest;
}

export interface ReplayModifiedInput {
  parentEntryId?: string | null;
  targetBaseUrl?: string;
  method: string;
  path: string;
  headers: HeaderEntry[];
  body: string;
}

async function readJson<T>(res: Response, fallbackMsg: string): Promise<T> {
  if (!res.ok) {
    const text = await res.text().catch(() => "");
    let parsedError: string | null = null;
    try {
      const parsed = JSON.parse(text) as { error?: string };
      if (typeof parsed.error === "string" && parsed.error.length > 0) {
        parsedError = parsed.error;
      }
    } catch {
      // use raw text
    }
    throw new Error(parsedError || text || `${fallbackMsg} (${res.status})`);
  }
  return (await res.json()) as T;
}

export async function fetchRequests(signal?: AbortSignal): Promise<CapturedRequest[]> {
  const res = await fetch(`${API_BASE}/requests`, {
    method: "GET",
    headers: { Accept: "application/json" },
    signal,
  });
  const data = await readJson<unknown>(res, "Inspector API error");
  return normalizeRequestsResponse(data);
}

export async function fetchStats(signal?: AbortSignal): Promise<TrafficStats> {
  const res = await fetch(`${API_BASE}/stats`, {
    method: "GET",
    headers: { Accept: "application/json" },
    signal,
  });
  return readJson<TrafficStats>(res, "Failed to load stats");
}

export async function replayRequest(id: string): Promise<ReplayResult> {
  const res = await fetch(`${API_BASE}/requests/${encodeURIComponent(id)}/replay`, {
    method: "POST",
    headers: { Accept: "application/json" },
  });
  const data = await readJson<Record<string, unknown>>(res, "Replay failed");
  const entry = normalizeRequest(data) ?? undefined;
  return {
    status: entry?.status ?? (typeof data.status === "number" ? data.status : undefined),
    id: entry?.id ?? (typeof data.id === "string" ? data.id : undefined),
    entry,
  };
}

export async function replayModified(input: ReplayModifiedInput): Promise<ReplayResult> {
  const res = await fetch(`${API_BASE}/replay-modified`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: JSON.stringify({
      parent_entry_id: input.parentEntryId ?? null,
      target_base_url: input.targetBaseUrl ?? "",
      method: input.method,
      path: input.path,
      headers: input.headers,
      body: encodeBytes(input.body),
    }),
  });
  const data = await readJson<Record<string, unknown>>(res, "Modified replay failed");
  const entry = normalizeRequest(data) ?? undefined;
  return {
    status: entry?.status,
    id: entry?.id,
    entry,
  };
}

export async function exportRequest(
  id: string,
  format: ExportFormat,
): Promise<{ content_type: string; body: string }> {
  const res = await fetch(
    `${API_BASE}/requests/${encodeURIComponent(id)}/export?format=${encodeURIComponent(format)}`,
    {
      method: "GET",
      headers: { Accept: "application/json" },
    },
  );
  return readJson<{ content_type: string; body: string }>(res, "Export failed");
}

export async function diffRequests(
  leftId: string,
  rightId: string,
): Promise<EntryDiffResult> {
  const res = await fetch(`${API_BASE}/diff`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: JSON.stringify({ left_id: leftId, right_id: rightId }),
  });
  return readJson<EntryDiffResult>(res, "Diff failed");
}

export async function clearRequests(): Promise<void> {
  const res = await fetch(`${API_BASE}/requests`, {
    method: "DELETE",
    headers: { Accept: "application/json" },
  });
  if (!res.ok) {
    throw new Error(`Clear failed (${res.status})`);
  }
}

export async function fetchPausedScopes(signal?: AbortSignal): Promise<string[]> {
  const res = await fetch(`${API_BASE}/capture`, {
    method: "GET",
    headers: { Accept: "application/json" },
    signal,
  });
  const data = await readJson<{ paused_scopes: string[] }>(res, "Failed to load capture state");
  return data.paused_scopes ?? [];
}

export async function toggleCapturePaused(
  scopeKey: string,
  paused: boolean,
): Promise<string[]> {
  const res = await fetch(`${API_BASE}/capture`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: JSON.stringify({ scope_key: scopeKey, paused }),
  });
  const data = await readJson<{ paused_scopes: string[] }>(res, "Failed to toggle capture");
  return data.paused_scopes ?? [];
}

export async function listBreakpointRules(signal?: AbortSignal): Promise<BreakpointRule[]> {
  const res = await fetch(`${API_BASE}/breakpoints`, {
    method: "GET",
    headers: { Accept: "application/json" },
    signal,
  });
  return readJson<BreakpointRule[]>(res, "Failed to load breakpoints");
}

export async function upsertBreakpointRule(rule: BreakpointRule): Promise<BreakpointRule> {
  const res = await fetch(`${API_BASE}/breakpoints`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: JSON.stringify(rule),
  });
  return readJson<BreakpointRule>(res, "Failed to save breakpoint");
}

export async function deleteBreakpointRule(id: string): Promise<void> {
  const res = await fetch(`${API_BASE}/breakpoints/${encodeURIComponent(id)}`, {
    method: "DELETE",
    headers: { Accept: "application/json" },
  });
  if (!res.ok) throw new Error(`Delete breakpoint failed (${res.status})`);
}

export async function getBreakpointsGlobalStatus(signal?: AbortSignal): Promise<boolean> {
  const res = await fetch(`${API_BASE}/breakpoints/status`, {
    method: "GET",
    headers: { Accept: "application/json" },
    signal,
  });
  const data = await readJson<{ enabled: boolean }>(res, "Failed to load breakpoint status");
  return Boolean(data.enabled);
}

export async function setBreakpointsGlobalStatus(enabled: boolean): Promise<boolean> {
  const res = await fetch(`${API_BASE}/breakpoints/status`, {
    method: "PUT",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: JSON.stringify({ enabled }),
  });
  const data = await readJson<{ enabled: boolean }>(res, "Failed to update breakpoint status");
  return Boolean(data.enabled);
}

export async function resetBreakpointHits(id: string): Promise<void> {
  const res = await fetch(`${API_BASE}/breakpoints/${encodeURIComponent(id)}/reset-hits`, {
    method: "POST",
    headers: { Accept: "application/json" },
  });
  if (!res.ok) throw new Error(`Reset breakpoint hits failed (${res.status})`);
}

export async function resolveAllPausedRequests(abort = false): Promise<number> {
  const res = await fetch(`${API_BASE}/breakpoints/paused/resolve-all`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: JSON.stringify({ action: abort ? "abort" : "continue" }),
  });
  const data = await readJson<{ resolved_count?: number; resolved?: number }>(
    res,
    "Failed to resolve paused requests",
  );
  return Number(data.resolved_count ?? data.resolved ?? 0);
}

export async function listPausedRequests(signal?: AbortSignal): Promise<PausedRequest[]> {
  const res = await fetch(`${API_BASE}/breakpoints/paused`, {
    method: "GET",
    headers: { Accept: "application/json" },
    signal,
  });
  return readJson<PausedRequest[]>(res, "Failed to load paused requests");
}

export async function resolvePausedRequest(
  id: string,
  resolution: BreakpointResolution,
): Promise<void> {
  const res = await fetch(
    `${API_BASE}/breakpoints/paused/${encodeURIComponent(id)}/resolve`,
    {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json",
      },
      body: JSON.stringify({ resolution }),
    },
  );
  if (!res.ok) {
    const text = await res.text().catch(() => "");
    throw new Error(text || `Resolve failed (${res.status})`);
  }
}

export async function listMockRules(signal?: AbortSignal): Promise<MockRule[]> {
  const res = await fetch(`${API_BASE}/mocks`, {
    method: "GET",
    headers: { Accept: "application/json" },
    signal,
  });
  return readJson<MockRule[]>(res, "Failed to load mocks");
}

export async function upsertMockRule(rule: MockRule): Promise<MockRule> {
  const res = await fetch(`${API_BASE}/mocks`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: JSON.stringify(rule),
  });
  return readJson<MockRule>(res, "Failed to save mock");
}

export async function deleteMockRule(id: string): Promise<void> {
  const res = await fetch(`${API_BASE}/mocks/${encodeURIComponent(id)}`, {
    method: "DELETE",
    headers: { Accept: "application/json" },
  });
  if (!res.ok) throw new Error(`Delete mock failed (${res.status})`);
}

export interface InspectorSocketHandlers {
  onOpen?: () => void;
  onClose?: () => void;
  onEvent: (event: InspectorEvent) => void;
}

/**
 * Zero-polling live WebSocket subscription to `/_inspector/api/events`
 * with automatic exponential-backoff reconnect.
 */
export function connectInspectorEvents(handlers: InspectorSocketHandlers): () => void {
  let closed = false;
  let socket: WebSocket | null = null;
  let retryDelay = 400;
  let retryTimer: number | null = null;

  const connect = () => {
    if (closed) return;
    const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
    const url = `${proto}//${window.location.host}${API_BASE}/events`;
    const ws = new WebSocket(url);
    socket = ws;

    ws.onopen = () => {
      retryDelay = 400;
      handlers.onOpen?.();
    };

    ws.onmessage = (evt) => {
      try {
        const parsed = JSON.parse(String(evt.data)) as InspectorEvent;
        if (parsed && typeof parsed.kind === "string") {
          handlers.onEvent(parsed);
        }
      } catch {
        // ignore malformed frames
      }
    };

    ws.onclose = () => {
      handlers.onClose?.();
      if (closed) return;
      retryTimer = window.setTimeout(() => {
        retryDelay = Math.min(retryDelay * 2, 5000);
        connect();
      }, retryDelay);
    };

    ws.onerror = () => {
      ws.close();
    };
  };

  connect();

  return () => {
    closed = true;
    if (retryTimer !== null) {
      window.clearTimeout(retryTimer);
    }
    socket?.close();
  };
}
