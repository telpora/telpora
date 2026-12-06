export type HeaderEntry = [string, string];

export interface WebhookDecode {
  provider: string;
  eventType?: string;
  summary?: string;
  verified?: boolean;
  fields?: Record<string, string>;
}

export interface CapturedRequest {
  id: string;
  method: string;
  path: string;
  query: string;
  status: number;
  durationMs: number;
  timestamp: string;
  requestHeaders: HeaderEntry[];
  responseHeaders: HeaderEntry[];
  requestBody: string;
  responseBody: string;
  requestSize: number;
  responseSize: number;
  webhook: WebhookDecode | null;
  replayedFrom: string | null;
}

export type MethodFilter = "ALL" | "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
export type StatusFilter = "ALL" | "2xx" | "3xx" | "4xx" | "5xx";

function normalizeHeaders(raw: unknown): HeaderEntry[] {
  if (!raw) return [];
  if (Array.isArray(raw)) {
    return raw
      .filter((item): item is [unknown, unknown] => Array.isArray(item) && item.length >= 2)
      .map(([k, v]) => [String(k), String(v)]);
  }
  if (typeof raw === "object") {
    return Object.entries(raw as Record<string, unknown>).map(([k, v]) => [
      k,
      Array.isArray(v) ? v.join(", ") : String(v ?? ""),
    ]);
  }
  return [];
}

function decodeBody(raw: unknown, base64Raw?: unknown): string {
  if (typeof raw === "string") return raw;
  if (Array.isArray(raw) && raw.every((n) => typeof n === "number")) {
    try {
      return new TextDecoder().decode(new Uint8Array(raw));
    } catch {
      return "";
    }
  }
  if (raw && typeof raw === "object") {
    try {
      return JSON.stringify(raw);
    } catch {
      return "";
    }
  }
  if (typeof base64Raw === "string" && base64Raw.length > 0) {
    try {
      return atob(base64Raw);
    } catch {
      return base64Raw;
    }
  }
  return "";
}

function normalizeWebhook(record: Record<string, unknown>): WebhookDecode | null {
  const nested = (record.webhook ?? record.decoded_webhook ?? record.decoded) as
    | Record<string, unknown>
    | null
    | undefined;

  if (nested && typeof nested === "object" && typeof nested.provider === "string" && nested.provider) {
    const rawFields = nested.fields ?? nested.metadata;
    const fields: Record<string, string> = {};
    if (rawFields && typeof rawFields === "object" && !Array.isArray(rawFields)) {
      for (const [k, v] of Object.entries(rawFields as Record<string, unknown>)) {
        fields[k] = String(v ?? "");
      }
    }
    return {
      provider: nested.provider,
      eventType:
        typeof nested.event_type === "string"
          ? nested.event_type
          : typeof nested.event === "string"
            ? nested.event
            : undefined,
      summary: typeof nested.summary === "string" ? nested.summary : undefined,
      verified: typeof nested.verified === "boolean" ? nested.verified : undefined,
      fields: Object.keys(fields).length > 0 ? fields : undefined,
    };
  }

  if (typeof record.webhook_provider === "string" && record.webhook_provider) {
    return {
      provider: record.webhook_provider,
      eventType: typeof record.webhook_event === "string" ? record.webhook_event : undefined,
      summary: typeof record.webhook_summary === "string" ? record.webhook_summary : undefined,
    };
  }

  return null;
}

function normalizeTimestamp(raw: unknown): string {
  if (typeof raw === "string" && raw.length > 0) return raw;
  if (typeof raw === "number" && Number.isFinite(raw)) {
    const ms = raw < 1e12 ? raw * 1000 : raw;
    return new Date(ms).toISOString();
  }
  return new Date().toISOString();
}

export function normalizeRequest(raw: unknown): CapturedRequest | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  const id = String(r.id ?? r.request_id ?? "");
  if (!id) return null;

  const rawPath = String(r.path ?? r.uri ?? r.url ?? "/");
  let path = rawPath;
  let query = typeof r.query === "string" ? r.query : "";
  if (!query && rawPath.includes("?")) {
    const idx = rawPath.indexOf("?");
    path = rawPath.slice(0, idx);
    query = rawPath.slice(idx + 1);
  }

  const requestBody = decodeBody(r.request_body ?? r.req_body, r.request_body_base64);
  const responseBody = decodeBody(r.response_body ?? r.res_body, r.response_body_base64);

  return {
    id,
    method: String(r.method ?? "GET").toUpperCase(),
    path,
    query,
    status: Number(r.status ?? r.response_status ?? 0),
    durationMs: Number(r.duration_ms ?? r.latency_ms ?? 0),
    timestamp: normalizeTimestamp(
      r.timestamp ?? r.timestamp_unix_ms ?? r.created_at ?? r.started_at,
    ),
    requestHeaders: normalizeHeaders(r.request_headers ?? r.req_headers),
    responseHeaders: normalizeHeaders(r.response_headers ?? r.res_headers),
    requestBody,
    responseBody,
    requestSize: Number(r.request_size ?? requestBody.length),
    responseSize: Number(r.response_size ?? responseBody.length),
    webhook: normalizeWebhook(r),
    replayedFrom: typeof r.replayed_from === "string" ? r.replayed_from : null,
  };
}

export function normalizeRequestsResponse(payload: unknown): CapturedRequest[] {
  const list = Array.isArray(payload)
    ? payload
    : payload && typeof payload === "object" && Array.isArray((payload as Record<string, unknown>).requests)
      ? ((payload as Record<string, unknown>).requests as unknown[])
      : payload && typeof payload === "object" && Array.isArray((payload as Record<string, unknown>).items)
        ? ((payload as Record<string, unknown>).items as unknown[])
        : [];

  const normalized: CapturedRequest[] = [];
  for (const item of list) {
    const parsed = normalizeRequest(item);
    if (parsed) normalized.push(parsed);
  }
  return normalized;
}
