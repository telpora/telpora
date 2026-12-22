export type HeaderEntry = [string, string];

export type TrafficKind = "http" | "web_socket" | "sse";
export type WsDirection = "client_to_server" | "server_to_client";
export type ExportFormat =
  | "curl"
  | "httpie"
  | "fetch"
  | "har"
  | "pest"
  | "reqwest"
  | "ai_markdown";

export interface WsFrameRecord {
  seq: number;
  direction: WsDirection;
  opcode: string;
  payload_preview: string;
  size_bytes: number;
  timestamp_unix_ms: number;
}

export interface SseEventRecord {
  seq: number;
  event?: string | null;
  id?: string | null;
  data: string;
  timestamp_unix_ms: number;
}

export interface WebhookDecode {
  provider: string;
  category?: "webhook" | "ai" | "custom" | string;
  eventType?: string;
  summary?: string;
  verified?: boolean;
  fields?: Record<string, string>;
}

export interface ProxyRewriteRecord {
  phase: "request" | "response";
  target: "header" | "body";
  name: string;
  original?: string | null;
  rewritten?: string | null;
  reason: string;
}

export interface CapturedRequest {
  id: string;
  routeId: string;
  scopeKey: string;
  kind: TrafficKind;
  clientIp: string;
  host: string | null;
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
  mocked: boolean;
  intercepted: boolean;
  breakpointRule: string | null;
  wsFrames: WsFrameRecord[];
  sseEvents: SseEventRecord[];
  proxyRewrites: ProxyRewriteRecord[];
  replayedFrom: string | null;
}

export interface TrafficStats {
  total_entries: number;
  errors_4xx: number;
  errors_5xx: number;
  ws_entries: number;
  sse_entries: number;
  mocked_entries: number;
  avg_duration_ms: number;
  paused_breakpoints: number;
  breakpoints_global_enabled?: boolean;
}

export type BreakpointPhase = "request" | "response" | "both" | "websocket";
export type WsDirectionFilter = "both" | "client_to_server" | "server_to_client";
export type PathMatchMode = "glob" | "regex" | "exact" | "prefix";
export type TimeoutAction = "continue" | "abort";
export type ConditionTarget =
  | "host"
  | "header"
  | "query_param"
  | "body"
  | "json_path"
  | "status_code";
export type ConditionOperator =
  | "exists"
  | "not_exists"
  | "equals"
  | "not_equals"
  | "contains"
  | "not_contains"
  | "regex";

export interface BreakpointCondition {
  target: ConditionTarget;
  name?: string | null;
  operator: ConditionOperator;
  value?: string | null;
  case_sensitive?: boolean;
}

export interface BreakpointRule {
  id: string;
  name: string;
  enabled: boolean;
  scope_key?: string | null;
  method?: string | null;
  path_pattern: string;
  path_match_mode?: PathMatchMode;
  phase?: BreakpointPhase;
  ws_direction?: WsDirectionFilter;
  conditions?: BreakpointCondition[];
  max_hits?: number | null;
  hit_count?: number;
  timeout_secs?: number | null;
  timeout_action?: TimeoutAction;
  skip_binary_assets?: boolean;
}

export interface PausedRequest {
  id: string;
  rule_id: string;
  rule_name: string;
  scope_key: string;
  route_id: string;
  host?: string | null;
  tunnel_name?: string | null;
  phase: BreakpointPhase;
  method: string;
  path: string;
  headers: HeaderEntry[];
  body: number[];
  body_truncated?: boolean;
  body_is_binary?: boolean;
  body_size_bytes?: number;
  response_status?: number | null;
  response_headers?: HeaderEntry[];
  response_body?: number[];
  response_body_truncated?: boolean;
  response_body_is_binary?: boolean;
  response_body_size_bytes?: number;
  response_decoded_from?: string | null;
  ws_direction?: WsDirection | null;
  ws_opcode?: string | null;
  ws_seq?: number | null;
  ws_entry_id?: string | null;
  paused_at_unix_ms: number;
  expires_at_unix_ms: number;
}

export type BreakpointResolution =
  | {
      action: "continue";
      method?: string | null;
      path?: string | null;
      headers?: HeaderEntry[] | null;
      body?: number[] | null;
      break_on_response?: boolean;
      delay_ms?: number | null;
    }
  | {
      action: "continue_response";
      status?: number | null;
      headers?: HeaderEntry[] | null;
      body?: number[] | null;
      delay_ms?: number | null;
    }
  | {
      action: "continue_ws_frame";
      payload?: number[] | null;
      is_binary?: boolean | null;
      delay_ms?: number | null;
    }
  | {
      action: "drop_ws_frame";
    }
  | {
      action: "respond";
      status: number;
      headers: HeaderEntry[];
      body: number[];
      delay_ms?: number | null;
    }
  | {
      action: "abort";
      reason?: string | null;
      status?: number | null;
    };

export interface MockRule {
  id: string;
  name: string;
  enabled: boolean;
  scope_key?: string | null;
  method?: string | null;
  path_pattern: string;
  status: number;
  headers: HeaderEntry[];
  body: string;
  delay_ms: number;
}

export type DiffChangeKind = "unchanged" | "added" | "removed" | "changed";

export interface HeaderDiffEntry {
  name: string;
  kind: DiffChangeKind;
  left: string | null;
  right: string | null;
}

export interface BodyDiffLine {
  kind: DiffChangeKind;
  text: string;
}

export interface EntryDiffResult {
  left_id: string;
  right_id: string;
  method_changed: boolean;
  left_method: string;
  right_method: string;
  path_changed: boolean;
  left_path: string;
  right_path: string;
  status_changed: boolean;
  left_status: number;
  right_status: number;
  duration_delta_ms: number;
  request_headers: HeaderDiffEntry[];
  response_headers: HeaderDiffEntry[];
  request_body_lines: BodyDiffLine[];
  response_body_lines: BodyDiffLine[];
}

export type InspectorEvent =
  | { kind: "entry_recorded"; entry: unknown }
  | { kind: "entry_updated"; entry: unknown }
  | { kind: "ws_frame"; entry_id: string; frame: WsFrameRecord }
  | { kind: "sse_event"; entry_id: string; event: SseEventRecord }
  | { kind: "breakpoint_hit"; paused: PausedRequest }
  | { kind: "breakpoint_resolved"; pause_id: string }
  | { kind: "rules_changed" }
  | { kind: "cleared"; tunnel: string | null }
  | { kind: "capture_paused_changed"; paused_scopes: string[] };

export type MethodFilter = "ALL" | "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
export type StatusFilter = "ALL" | "2xx" | "3xx" | "4xx" | "5xx";
export type KindFilter = "ALL" | TrafficKind;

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

export function decodeBytes(raw: unknown, base64Raw?: unknown): string {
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

export function encodeBytes(text: string): number[] {
  return Array.from(new TextEncoder().encode(text));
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
      category: typeof nested.category === "string" ? nested.category : undefined,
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

function normalizeKind(raw: unknown): TrafficKind {
  if (raw === "web_socket" || raw === "websocket" || raw === "ws") return "web_socket";
  if (raw === "sse") return "sse";
  return "http";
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

  const requestBody = decodeBytes(r.request_body ?? r.req_body, r.request_body_base64);
  const responseBody = decodeBytes(r.response_body ?? r.res_body, r.response_body_base64);
  const routeId = String(r.route_id ?? "");
  const scopeKey =
    typeof r.scope_key === "string" && r.scope_key.trim().length > 0 ? r.scope_key : routeId;
  const replayedFrom =
    typeof r.replayed_from === "string"
      ? r.replayed_from
      : routeId.startsWith("replay:")
        ? routeId.slice("replay:".length)
        : null;

  return {
    id,
    routeId,
    scopeKey,
    kind: normalizeKind(r.kind),
    clientIp: String(r.client_ip ?? ""),
    host: typeof r.host === "string" ? r.host : null,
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
    mocked: Boolean(r.mocked),
    intercepted: Boolean(r.intercepted),
    breakpointRule: typeof r.breakpoint_rule === "string" ? r.breakpoint_rule : null,
    wsFrames: Array.isArray(r.ws_frames) ? (r.ws_frames as WsFrameRecord[]) : [],
    sseEvents: Array.isArray(r.sse_events) ? (r.sse_events as SseEventRecord[]) : [],
    proxyRewrites: Array.isArray(r.proxy_rewrites)
      ? (r.proxy_rewrites as ProxyRewriteRecord[])
      : [],
    replayedFrom,
  };
}

export function normalizeRequestsResponse(payload: unknown): CapturedRequest[] {
  const list = Array.isArray(payload)
    ? payload
    : payload &&
        typeof payload === "object" &&
        Array.isArray((payload as Record<string, unknown>).requests)
      ? ((payload as Record<string, unknown>).requests as unknown[])
      : payload &&
          typeof payload === "object" &&
          Array.isArray((payload as Record<string, unknown>).items)
        ? ((payload as Record<string, unknown>).items as unknown[])
        : [];

  const normalized: CapturedRequest[] = [];
  for (const item of list) {
    const parsed = normalizeRequest(item);
    if (parsed) normalized.push(parsed);
  }
  return normalized;
}
