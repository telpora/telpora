import { normalizeRequestsResponse, type CapturedRequest } from "./types";

const API_BASE = "/_inspector/api";

export interface ReplayResult {
  status?: number;
  id?: string;
}

export async function fetchRequests(signal?: AbortSignal): Promise<CapturedRequest[]> {
  const res = await fetch(`${API_BASE}/requests`, {
    method: "GET",
    headers: { Accept: "application/json" },
    signal,
  });
  if (!res.ok) {
    throw new Error(`Inspector API error (${res.status})`);
  }
  const data: unknown = await res.json();
  return normalizeRequestsResponse(data);
}

export async function replayRequest(id: string): Promise<ReplayResult> {
  const res = await fetch(`${API_BASE}/requests/${encodeURIComponent(id)}/replay`, {
    method: "POST",
    headers: { Accept: "application/json" },
  });
  if (!res.ok) {
    const text = await res.text().catch(() => "");
    throw new Error(text || `Replay failed (${res.status})`);
  }
  try {
    const data = (await res.json()) as Record<string, unknown>;
    return {
      status: typeof data.status === "number" ? data.status : undefined,
      id: typeof data.id === "string" ? data.id : undefined,
    };
  } catch {
    return {};
  }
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
