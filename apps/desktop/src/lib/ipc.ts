import { invoke } from "@tauri-apps/api/core";

export type Edition = "cloud" | "server";

export interface ProfileRecord {
  name: string;
  server_url: string;
  edition: Edition;
  workspace_id: string | null;
  default_region: string | null;
  token_ref: string;
  mcp_token_configured: boolean;
}

export interface ServerCapabilities {
  edition: Edition;
  min_cli_version: string;
  auth_methods: string[];
  features: string[];
}

export interface WhoamiInfo {
  subject: string;
  workspace_name: string;
  plan: string;
  token_prefix: string;
  scopes: string[];
  motd: string | null;
}

export interface ProfileSnapshot {
  profile: ProfileRecord;
  capabilities: ServerCapabilities;
  whoami: WhoamiInfo;
}

export interface LocalTunnel {
  id: string;
  profile: string;
  protocol: string;
  public_url: string;
  local_target: string;
  region: string | null;
  status: string;
  requests: number;
}

export interface McpPortOverride {
  port: number;
  reason: string;
  confirmed_out_of_band: boolean;
}

export interface McpPolicyState {
  localhost_only: boolean;
  default_ttl_minutes: number;
  hard_blocked_ports: number[];
  overrides: McpPortOverride[];
}

export interface SaveProfileInput {
  name: string;
  server_url: string;
  edition: Edition;
  workspace_id: string | null;
  default_region: string | null;
}

export interface StartTunnelInput {
  protocol: string;
  local_port: number;
  subdomain: string | null;
  region: string | null;
}

export interface ConfirmMcpPortInput {
  port: number;
  reason: string;
  confirmation_phrase: string;
}

const HARD_BLOCKED_PORTS = [22, 2375, 2376, 3306, 5432, 6379, 9200, 27017];

function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>)
  );
}

// Browser-preview fallback state when running `pnpm dev` outside the Tauri shell.
const fallbackState: {
  activeProfile: string;
  profiles: ProfileRecord[];
  tunnels: LocalTunnel[];
  overrides: McpPortOverride[];
  seq: number;
} = {
  activeProfile: "cloud",
  profiles: [
    {
      name: "cloud",
      server_url: "https://api.telpora.com",
      edition: "cloud",
      workspace_id: "ws_personal",
      default_region: "auto",
      token_ref: "keychain:telpora/cloud/usr",
      mcp_token_configured: true,
    },
    {
      name: "homelab",
      server_url: "https://tunnel.example.internal",
      edition: "server",
      workspace_id: null,
      default_region: null,
      token_ref: "keychain:telpora/homelab/srv",
      mcp_token_configured: true,
    },
  ],
  tunnels: [],
  overrides: [],
  seq: 1,
};

function buildFallbackSnapshot(profile: ProfileRecord): ProfileSnapshot {
  if (profile.edition === "cloud") {
    return {
      profile,
      capabilities: {
        edition: "cloud",
        min_cli_version: "0.1.0",
        auth_methods: ["device_flow", "token"],
        features: ["http", "tcp", "regions", "inbox", "fanout", "teams", "billing"],
      },
      whoami: {
        subject: "owner@telpora.dev",
        workspace_name: profile.workspace_id ?? "personal",
        plan: "pro",
        token_prefix: "tlp_usr_",
        scopes: ["tunnel:http", "tunnel:tcp", "domains:write"],
        motd: null,
      },
    };
  }

  return {
    profile,
    capabilities: {
      edition: "server",
      min_cli_version: "0.1.0",
      auth_methods: ["device_flow", "token"],
      features: ["http", "tcp"],
    },
    whoami: {
      subject: "selfhosted-owner",
      workspace_name: "Personal Server",
      plan: "selfhosted",
      token_prefix: "tlp_srv_",
      scopes: ["tunnel:http", "tunnel:tcp"],
      motd: null,
    },
  };
}

export async function listProfiles(): Promise<ProfileRecord[]> {
  if (isTauriRuntime()) {
    return invoke<ProfileRecord[]>("list_profiles");
  }
  return [...fallbackState.profiles];
}

export async function selectProfile(name: string): Promise<ProfileSnapshot> {
  if (isTauriRuntime()) {
    return invoke<ProfileSnapshot>("select_profile", { name });
  }
  const found = fallbackState.profiles.find((p) => p.name === name);
  if (!found) throw new Error(`Profile '${name}' not found`);
  fallbackState.activeProfile = found.name;
  return buildFallbackSnapshot(found);
}

export async function getCapabilities(profileName?: string): Promise<ProfileSnapshot> {
  if (isTauriRuntime()) {
    return invoke<ProfileSnapshot>("get_capabilities", {
      profileName: profileName ?? null,
    });
  }
  const target = profileName ?? fallbackState.activeProfile;
  const found =
    fallbackState.profiles.find((p) => p.name === target) ?? fallbackState.profiles[0];
  return buildFallbackSnapshot(found);
}

export async function saveProfile(input: SaveProfileInput): Promise<ProfileRecord> {
  if (isTauriRuntime()) {
    return invoke<ProfileRecord>("save_profile", { input });
  }
  const name = input.name.trim().toLowerCase();
  const record: ProfileRecord = {
    name,
    server_url: input.server_url.trim(),
    edition: input.edition,
    workspace_id: input.workspace_id,
    default_region: input.default_region,
    token_ref: `keychain:telpora/${name}/${input.edition === "cloud" ? "usr" : "srv"}`,
    mcp_token_configured: false,
  };
  const idx = fallbackState.profiles.findIndex((p) => p.name === name);
  if (idx >= 0) {
    fallbackState.profiles[idx] = record;
  } else {
    fallbackState.profiles.push(record);
  }
  return record;
}

export async function deleteProfile(name: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("delete_profile", { name });
  }
  if (fallbackState.profiles.length <= 1) {
    throw new Error("Cannot delete the last remaining profile");
  }
  fallbackState.profiles = fallbackState.profiles.filter((p) => p.name !== name);
  if (fallbackState.activeProfile === name) {
    fallbackState.activeProfile = fallbackState.profiles[0].name;
  }
}

export async function listTunnels(): Promise<LocalTunnel[]> {
  if (isTauriRuntime()) {
    return invoke<LocalTunnel[]>("list_tunnels");
  }
  return [...fallbackState.tunnels];
}

export async function startTunnel(input: StartTunnelInput): Promise<LocalTunnel> {
  if (isTauriRuntime()) {
    return invoke<LocalTunnel>("start_tunnel", { input });
  }
  const seq = fallbackState.seq++;
  const active =
    fallbackState.profiles.find((p) => p.name === fallbackState.activeProfile) ??
    fallbackState.profiles[0];
  const domain = active.server_url
    .replace(/^https?:\/\//, "")
    .replace(/^api\./, "")
    .replace(/\/$/, "");
  const host = input.subdomain?.trim() || `app-${seq}`;
  const tunnel: LocalTunnel = {
    id: `tun_${seq}`,
    profile: active.name,
    protocol: input.protocol,
    public_url:
      input.protocol === "tcp"
        ? `tcp://${domain}:${20000 + seq}`
        : `https://${host}.${domain}`,
    local_target: `127.0.0.1:${input.local_port}`,
    region: active.edition === "cloud" ? (input.region ?? "auto") : null,
    status: "active",
    requests: 0,
  };
  fallbackState.tunnels.push(tunnel);
  return tunnel;
}

export async function stopTunnel(id: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("stop_tunnel", { id });
  }
  fallbackState.tunnels = fallbackState.tunnels.filter((t) => t.id !== id);
}

export async function getMcpPolicy(): Promise<McpPolicyState> {
  if (isTauriRuntime()) {
    return invoke<McpPolicyState>("get_mcp_policy");
  }
  return {
    localhost_only: true,
    default_ttl_minutes: 30,
    hard_blocked_ports: [...HARD_BLOCKED_PORTS],
    overrides: [...fallbackState.overrides],
  };
}

export async function confirmMcpPortOverride(
  input: ConfirmMcpPortInput,
): Promise<McpPolicyState> {
  if (isTauriRuntime()) {
    return invoke<McpPolicyState>("confirm_mcp_port_override", { input });
  }
  const expected = `ALLOW PORT ${input.port}`;
  if (input.confirmation_phrase.trim() !== expected) {
    throw new Error(`Confirmation phrase mismatch; expected '${expected}'`);
  }
  fallbackState.overrides = fallbackState.overrides.filter((o) => o.port !== input.port);
  fallbackState.overrides.push({
    port: input.port,
    reason: input.reason.trim() || "User confirmed via Desktop workbench",
    confirmed_out_of_band: true,
  });
  return getMcpPolicy();
}

export async function revokeMcpPortOverride(port: number): Promise<McpPolicyState> {
  if (isTauriRuntime()) {
    return invoke<McpPolicyState>("revoke_mcp_port_override", { port });
  }
  fallbackState.overrides = fallbackState.overrides.filter((o) => o.port !== port);
  return getMcpPolicy();
}
