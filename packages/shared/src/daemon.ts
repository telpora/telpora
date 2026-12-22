import type { Capabilities, Edition, Whoami } from "./protocol.js";

export type TrafficKind = "http" | "web_socket" | "sse";
export type WsDirection = "client_to_server" | "server_to_client";
export type TunnelOrigin = "user" | "mcp";
export type ProxyMode = "smart" | "passthrough";
export type LocalHttpsMode = "auto" | "always" | "never";

export interface ProxyConfig {
  mode: ProxyMode;
  local_https: LocalHttpsMode;
  rewrite_headers: boolean;
  rewrite_html: boolean;
  upgrade_insecure: boolean;
  warnings: boolean;
}

export interface ProxyConfigOverride {
  mode?: ProxyMode | null;
  local_https?: LocalHttpsMode | null;
  rewrite_headers?: boolean | null;
  rewrite_html?: boolean | null;
  upgrade_insecure?: boolean | null;
  warnings?: boolean | null;
}

export interface ProxyRewriteRecord {
  phase: "request" | "response";
  target: "header" | "body";
  name: string;
  original?: string | null;
  rewritten?: string | null;
  reason: string;
}

export interface ProxyWarningPayload {
  id: string;
  tunnel_id: string;
  dismiss_key: string;
  framework: string;
  title: string;
  fix_snippet: string;
  file_hint: string;
  sample_url: string;
}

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

export interface DecodedWebhook {
  provider: string;
  display_name: string;
  category: string;
  event_type: string | null;
  delivery_id: string | null;
  fields?: Record<string, string>;
  summary?: Array<[string, string]>;
}

export interface CapturedExchange {
  id: string;
  trace_id?: string | null;
  route_id: string;
  scope_key: string;
  kind: TrafficKind;
  client_ip: string;
  timestamp_unix_ms: number;
  duration_ms: number;
  method: string;
  path: string;
  host?: string | null;
  request_headers: Array<[string, string]>;
  request_body: number[];
  status: number;
  response_headers: Array<[string, string]>;
  response_body: number[];
  decoded_webhook?: DecodedWebhook | null;
  mocked: boolean;
  intercepted?: boolean;
  breakpoint_rule?: string | null;
  ws_frames: WsFrameRecord[];
  sse_events: SseEventRecord[];
  proxy_rewrites?: ProxyRewriteRecord[];
}

export interface ManagedTunnel {
  id: string;
  name: string;
  profile: string;
  edition: Edition;
  kind: string;
  origin: TunnelOrigin;
  scope_key: string;
  public_urls: string[];
  local_target: string;
  region?: string | null;
  status: string;
  started_at_unix_ms: number;
  expires_at_unix_ms?: number | null;
  last_error?: string | null;
  path_routes: string[];
  stack_id?: string | null;
  saved_target_id?: string | null;
  local_https_detected?: boolean;
  local_https_fallback_reason?: string | null;
  proxy?: ProxyConfig;
}

export interface DaemonHealth {
  ok: boolean;
  pid: number;
  version: string;
  uptime_secs: number;
  active_tunnels: number;
  total_tunnels: number;
  inspector_url: string | null;
  log_path: string;
  active_profile: string | null;
}

export interface ProfileRecord {
  name: string;
  server_url: string;
  edition: Edition;
  workspace_id: string | null;
  default_region: string | null;
  token_ref: string;
  active: boolean;
  interactive_token_configured: boolean;
  mcp_token_configured: boolean;
}

export type ConnectionAuthState =
  | "authenticated"
  | "offline"
  | "needs_reauth"
  | "unauthenticated";

export interface WorkspaceSummary {
  id: string;
  name: string;
  slug: string;
  plan: string;
  role: string;
  is_personal: boolean;
  require_two_factor: boolean;
}

export interface ProfileSnapshot {
  profile: ProfileRecord;
  capabilities?: Capabilities | null;
  whoami?: Whoami | null;
  reachable: boolean;
  error?: string | null;
  auth_state?: ConnectionAuthState;
  workspaces?: WorkspaceSummary[];
  active_workspace?: WorkspaceSummary | null;
  mcp_configured?: boolean;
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
  phase?: BreakpointPhase;
  ws_direction?: WsDirectionFilter;
  scope_key?: string | null;
  method?: string | null;
  path_pattern: string;
  path_match_mode?: PathMatchMode;
  conditions?: BreakpointCondition[];
  skip_binary_assets?: boolean;
  max_hits?: number | null;
  hit_count?: number;
  timeout_secs?: number | null;
  timeout_action?: TimeoutAction;
}

export interface BreakpointsGlobalStatus {
  enabled: boolean;
}

export interface RuleMatchSample {
  id: string;
  method: string;
  path: string;
  status: number;
  host?: string | null;
}

export interface RuleMatchPreview {
  matched_count: number;
  total_count: number;
  samples: RuleMatchSample[];
}

export interface PausedRequest {
  id: string;
  rule_id: string;
  rule_name: string;
  phase?: BreakpointPhase;
  scope_key: string;
  route_id: string;
  host?: string | null;
  tunnel_name?: string | null;
  method: string;
  path: string;
  headers: Array<[string, string]>;
  body: number[];
  body_size_bytes?: number;
  body_truncated?: boolean;
  body_is_binary?: boolean;
  paused_at_unix_ms: number;
  expires_at_unix_ms?: number;
  response_status?: number | null;
  response_headers?: Array<[string, string]>;
  response_body?: number[];
  response_body_size_bytes?: number;
  response_body_truncated?: boolean;
  response_body_is_binary?: boolean;
  response_decoded_from?: string | null;
  ws_direction?: WsDirection | null;
  ws_opcode?: string | null;
  ws_seq?: number | null;
  ws_entry_id?: string | null;
}

export type BreakpointResolution =
  | {
      action: "continue";
      method?: string | null;
      path?: string | null;
      headers?: Array<[string, string]> | null;
      body?: number[] | null;
      break_on_response?: boolean;
      delay_ms?: number | null;
    }
  | {
      action: "continue_response";
      status?: number | null;
      headers?: Array<[string, string]> | null;
      body?: number[] | null;
      delay_ms?: number | null;
    }
  | {
      action: "respond";
      status: number;
      headers: Array<[string, string]>;
      body: number[];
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
  headers: Array<[string, string]>;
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

export interface DecoderSummary {
  name: string;
  display_name: string;
  category: string;
  builtin: boolean;
  header_match: string | null;
  path_contains: string | null;
  raw_toml: string | null;
}

export interface DiscoveredService {
  id: string;
  name: string;
  source: string;
  target_url: string;
  port?: number | null;
  hint?: string | null;
  path?: string | null;
  tls?: boolean | null;
  paused?: boolean | null;
  framework?: string | null;
  favicon?: string | null;
  target_key?: string | null;
  saved_target?: SavedTarget | null;
}

export interface McpPortOverride {
  port: number;
  reason: string;
  confirmed_at_unix: number;
}

export interface McpPolicyState {
  localhost_only: boolean;
  default_ttl_minutes: number;
  hard_blocked_ports: number[];
  overrides: McpPortOverride[];
}

export type CliInstallStatus =
  | { state: "installed"; link_path: string; target_path: string; in_path: boolean }
  | { state: "outdated"; link_path: string; bundled_path: string }
  | { state: "standalone_detected"; existing_path: string }
  | { state: "not_installed"; bundled_path: string }
  | { state: "bundled_missing" };

export interface ServiceStatus {
  platform: string;
  installed: boolean;
  unit_path: string;
}

export interface McpClientStatus {
  id: string;
  display_name: string;
  config_path: string;
  detected: boolean;
  installed: boolean;
  read_only: boolean;
}

export interface AgentSkillStatus {
  global: boolean;
  path: string;
  installed: boolean;
}

export type AiProvider = "openai" | "anthropic" | "gemini" | "openai_compatible";

export interface AiCopilotConfig {
  enabled: boolean;
  provider: AiProvider;
  model: string;
  base_url?: string | null;
  api_key_configured: boolean;
}

export interface ExportResponse {
  content_type: string;
  body: string;
}

export interface ProjectTunnelConfig {
  kind: string;
  target: string;
  subdomain?: string | null;
  domain?: string | null;
  port?: number | null;
  host_header?: string | null;
  spa: boolean;
  dir_listing: boolean;
  prevent_cors: boolean;
  env_key?: string | null;
  replay_inbox: boolean;
  routes: Array<{ prefix: string; target: string }>;
  headers: {
    request_set: Record<string, string>;
    response_set: Record<string, string>;
  };
  policy: {
    allow_cidrs: string[];
    deny_cidrs: string[];
    allow_presets: string[];
    basic_auth?: string | null;
    bearer_token?: string | null;
    email_auth: string[];
    verify_webhook?: string | null;
    rate_limit_rpm?: number | null;
    max_payload_bytes?: number | null;
  };
}

export interface RegionInfo {
  slug: string;
  name: string;
  ws_url: string;
  probe_url: string;
  healthy: boolean;
  load_factor: number;
}

export interface ProjectConfig {
  name?: string | null;
  profile?: string | null;
  region?: string | null;
  tunnels: Record<string, ProjectTunnelConfig>;
}

export type PresetScope = "system" | "workspace" | "local";

export interface StackPresetRecord {
  id: string;
  slug: string;
  scope: PresetScope;
  name: string;
  description: string;
  category: string;
  tags: string[];
  toml: string;
  is_featured: boolean;
  sort_order: number;
  read_only: boolean;
  updated_at?: string | null;
}

export interface SavedStack {
  id: string;
  name: string;
  description: string;
  toml: string;
  file_path?: string | null;
  profile?: string | null;
  preset_slug?: string | null;
  updated_at_ms: number;
}

export interface TargetHealth {
  key: string;
  kind: string;
  target: string;
  reachable: boolean;
  detail: string;
}

export interface DetectedStack {
  name: string;
  description: string;
  detected_frameworks: string[];
  toml: string;
  config: ProjectConfig;
  base_dir: string;
}

export interface StackEnvResponse {
  env: string;
  running: boolean;
}

export type TargetKind = "http" | "static" | "tcp";

export interface SavedSecretFlags {
  has_basic_auth: boolean;
  basic_auth_username?: string | null;
  has_bearer_token: boolean;
  has_verify_webhook: boolean;
  verify_webhook_provider?: string | null;
}

export interface SavedTargetPolicy {
  allow_cidrs: string[];
  deny_cidrs: string[];
  allow_presets: string[];
  email_auth: string[];
  rate_limit_rpm?: number | null;
  max_payload_bytes?: number | null;
}

export interface SavedTarget {
  id: string;
  profile: string;
  workspace_id?: string | null;
  kind: TargetKind;
  target_key: string;
  target: string;
  source?: string | null;
  name?: string | null;
  subdomain?: string | null;
  domain?: string | null;
  region?: string | null;
  remote_port?: number | null;
  host_header?: string | null;
  routes: string[];
  request_headers: string[];
  response_headers: string[];
  prevent_cors: boolean;
  no_vite: boolean;
  no_inbox_replay: boolean;
  spa: boolean;
  dir_listing: boolean;
  policy: SavedTargetPolicy;
  secrets: SavedSecretFlags;
  updated_at_ms: number;
  last_used_at_ms?: number | null;
}

export type SecretUpdate =
  | { op: "keep" }
  | { op: "set"; value: string }
  | { op: "clear" };

export interface TargetSecretUpdates {
  basic_auth?: SecretUpdate;
  bearer_token?: SecretUpdate;
  verify_webhook?: SecretUpdate;
}

export interface SaveTargetInput {
  id?: string | null;
  kind: TargetKind;
  target: string;
  source?: string | null;
  name?: string | null;
  subdomain?: string | null;
  domain?: string | null;
  region?: string | null;
  remote_port?: number | null;
  host_header?: string | null;
  routes?: string[];
  request_headers?: string[];
  response_headers?: string[];
  prevent_cors?: boolean;
  no_vite?: boolean;
  no_inbox_replay?: boolean;
  spa?: boolean;
  dir_listing?: boolean;
  policy?: Partial<SavedTargetPolicy>;
  secret_updates?: TargetSecretUpdates;
}

export type TomlSchemaKind = "stack" | "preset" | "decoder";

export type TomlSeverity = "error" | "warning" | "info";

export interface TomlDiagnostic {
  from: number;
  to: number;
  line: number;
  column: number;
  severity: TomlSeverity;
  message: string;
  hint?: string | null;
}
