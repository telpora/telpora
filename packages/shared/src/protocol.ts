/**
 * Wire protocol, discovery, and device-flow contracts matching `crates/protocol`.
 */

export type Edition = "server" | "cloud";

export type AuthMethod = "password" | "device" | "oauth" | "passkey" | "sso";

export type TokenPrefix = "tlp_usr_" | "tlp_ci_" | "tlp_mcp_" | "tlp_srv_";

export type FeatureFlags = Record<string, boolean>;

/** Response payload for pre-auth `GET /api/v1/capabilities`. */
export interface Capabilities {
  edition: Edition;
  protocol_version: number;
  minimum_client_version: string;
  recommended_client_version: string;
  auth_methods: AuthMethod[];
  features: FeatureFlags;
}

/** Response payload for authenticated `GET /api/v1/whoami`. */
export interface Whoami {
  edition: Edition;
  user_id: string;
  email: string;
  workspace_id?: string | null;
  workspace_slug?: string | null;
  plan?: string | null;
  token_prefix: TokenPrefix;
  scopes: string[];
  features: FeatureFlags;
  motd?: string | null;
}

export type RouteKind = "http" | "tcp";

export interface BasicAuth {
  username: string;
  password_sha256: string;
}

export type HmacAlgorithm = "sha256";

export interface Hmac {
  header: string;
  secret: string;
  algorithm: HmacAlgorithm;
  prefix?: string | null;
}

export interface Policy {
  basic_auth?: BasicAuth | null;
  bearer_token?: string | null;
  ip_allow: string[];
  ip_deny?: string[];
  hmac?: Hmac | null;
}

export interface UpdateNotice {
  latest_version: string;
  download_url: string;
  mandatory: boolean;
}

export interface Route {
  id: string;
  kind: RouteKind;
  host?: string | null;
  region?: string | null;
  port?: number | null;
  target: string;
  policy?: Policy | null;
  extra?: Record<string, unknown> | null;
}

export interface Limits {
  max_bytes_per_sec?: number | null;
  max_requests_per_min?: number | null;
  max_payload_bytes?: number | null;
  max_session_seconds?: number | null;
}

export interface Grant {
  session_id: string;
  edition: Edition;
  workspace_id?: string | null;
  reconnect_token: string;
  grace_hold_secs: number;
  routes: Route[];
  limits: Limits;
  update_notice?: UpdateNotice | null;
  extra?: Record<string, unknown> | null;
}

export type RejectCode =
  | "unauthorized"
  | "forbidden_scope"
  | "suspended"
  | "quota_exceeded"
  | "route_taken"
  | "region_full"
  | "client_outdated"
  | "rate_limited"
  | "invalid_request";

export interface Reject {
  code: RejectCode;
  message: string;
  retry_after_secs?: number | null;
}

export interface RouteRequest {
  id: string;
  kind: RouteKind;
  subdomain?: string | null;
  domain?: string | null;
  port?: number | null;
  target: string;
  policy?: Policy | null;
  extra?: Record<string, unknown> | null;
}

export type RouteState = "active" | "grace_hold";

export interface RouteLock {
  edge_id: string;
  session_id: string;
  route_id: string;
  workspace_id?: string | null;
  state: RouteState;
  expires_at_unix?: number | null;
}

/** RFC 8628 Device Authorization Flow (`POST /api/v1/auth/device/code` & `/poll`). */
export interface DeviceCodeRequest {
  client_name?: string;
  scopes?: string[];
}

export interface DeviceCodeResponse {
  device_code: string;
  user_code: string;
  verification_uri: string;
  verification_uri_complete?: string | null;
  expires_in: number;
  interval: number;
}

export interface DevicePollRequest {
  device_code: string;
}

export type DevicePollStatus =
  | "authorization_pending"
  | "slow_down"
  | "expired_token"
  | "access_denied"
  | "approved";

export interface DevicePollResponse {
  status: DevicePollStatus;
  access_token?: string | null;
  token_prefix?: TokenPrefix | null;
  scopes?: string[];
}

export interface DeviceApproveRequest {
  user_code: string;
  token_name?: string;
  scopes?: string[];
}

/** Detects the typed Telpora token prefix from a raw plaintext token. */
export function detectTokenPrefix(token: string): TokenPrefix | null {
  if (token.startsWith("tlp_usr_")) return "tlp_usr_";
  if (token.startsWith("tlp_ci_")) return "tlp_ci_";
  if (token.startsWith("tlp_mcp_")) return "tlp_mcp_";
  if (token.startsWith("tlp_srv_")) return "tlp_srv_";
  return null;
}
