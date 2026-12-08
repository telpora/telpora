/**
 * Personal self-hosted server (`apps/server`) panel & API payload contracts.
 * Matches `apps/server/src/{api,storage,bridge}.rs`.
 */

import type { Policy, Route, TokenPrefix } from "./protocol.js";

/** Standard API error body returned by server endpoints. */
export interface ApiError {
  error?: string;
  code?: string;
  message?: string;
  field_errors?: Record<string, string>;
}

/** Server TLS mode (`src/config.rs`). */
export type TlsMode = "auto" | "manual" | "proxy";

/** Owner setup & web session auth (`GET /panel/api/status`, `/setup`, `/login`, `/me`). */
export interface PanelStatus {
  initialized: boolean;
  base_domain: string;
  tls_mode: TlsMode;
}

export interface SetupRequest {
  email: string;
  password: string;
}

export interface LoginRequest {
  email: string;
  password: string;
}

export interface OwnerProfile {
  email: string;
  created_at: number;
}

/** Live active tunnel (`GET /panel/api/tunnels`). */
export interface ActiveTunnel {
  session_id: string;
  token_name: string;
  client_ip: string;
  client_version: string;
  connected_at: number;
  routes: Route[];
  bytes_in: number;
  bytes_out: number;
  requests: number;
}

/** Reserved subdomain (`subdomains` table). */
export interface Subdomain {
  id: string;
  name: string;
  policy: Policy | null;
  created_at: number;
  updated_at: number;
}

export interface CreateSubdomainRequest {
  name: string;
  policy?: Policy | null;
}

/** Custom domain (`domains` table). */
export interface CustomDomain {
  id: string;
  host: string;
  verified_at: number | null;
  policy: Policy | null;
  created_at: number;
  updated_at: number;
}

export interface CreateDomainRequest {
  host: string;
  verified?: boolean;
  policy?: Policy | null;
}

/** Static TCP port (`tcp_ports` table). */
export interface TcpPort {
  id: string;
  port: number;
  policy: Policy | null;
  created_at: number;
  updated_at: number;
}

export interface CreateTcpPortRequest {
  port: number;
  policy?: Policy | null;
}

/** Unified policies overview (`GET /panel/api/policies`). */
export type PolicyTargetKind = "subdomain" | "domain" | "tcp";

export interface PoliciesOverview {
  subdomains: Subdomain[];
  domains: CustomDomain[];
  tcp_ports: TcpPort[];
}

export interface UpdatePolicyRequest {
  policy: Policy | null;
}

/** Personal scoped API tokens (`tokens` table). */
export type TokenScope =
  | "tunnel:http"
  | "tunnel:tcp"
  | "subdomains:write"
  | "domains:write"
  | "tcp:write"
  | "tokens:write"
  | "admin";

export interface ApiToken {
  id: string;
  name: string;
  kind?: "device" | "manual";
  device_name?: string | null;
  prefix: TokenPrefix | string;
  scopes: string[];
  expires_at: number | null;
  last_used_at: number | null;
  revoked_at: number | null;
  created_at: number;
}

export interface CreateTokenRequest {
  name: string;
  scopes?: string[];
  expires_at?: number | null;
}

export interface CreatedTokenResponse {
  token: ApiToken;
  plaintext: string;
}

/** RFC 8628 pending device authorization record (`GET /panel/api/device`). */
export type DeviceCodeStatus = "pending" | "approved" | "denied" | "consumed";

export interface DeviceCodeRecord {
  user_code: string;
  client_name: string;
  scopes: string[];
  status: DeviceCodeStatus;
  expires_at: number;
  created_at: number;
  approved_at: number | null;
}

/** Server settings (`GET /panel/api/settings`, `PUT /panel/api/settings`). */
export interface ServerSettings {
  base_domain: string;
  tls_mode: TlsMode;
  ephemeral_slots: number;
  proxy_cidrs: string[];
  custom: Record<string, string>;
}

export interface UpdateSettingsRequest {
  base_domain?: string;
  ephemeral_slots?: number;
}
