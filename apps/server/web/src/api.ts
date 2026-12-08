import type {
  ActiveTunnel,
  ApiToken,
  CreateDomainRequest,
  CreateSubdomainRequest,
  CreateTcpPortRequest,
  CreateTokenRequest,
  CreatedTokenResponse,
  CustomDomain,
  DeviceCodeRecord,
  LoginRequest,
  OwnerProfile,
  PanelStatus,
  PoliciesOverview,
  Policy,
  PolicyTargetKind,
  ServerSettings,
  SetupRequest,
  Subdomain,
  TcpPort,
  UpdateSettingsRequest,
} from "@telpora/shared";

export class PanelApiError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, {
    credentials: "same-origin",
    headers: {
      "Content-Type": "application/json",
      ...init?.headers,
    },
    ...init,
  });

  if (res.status === 204) {
    return undefined as T;
  }

  const text = await res.text();
  const data = text ? (JSON.parse(text) as unknown) : null;

  if (!res.ok) {
    const errObj = (data && typeof data === "object" ? data : {}) as {
      error?: string;
      message?: string;
    };
    throw new PanelApiError(
      res.status,
      errObj.message ?? errObj.error ?? `Request failed (${res.status})`,
    );
  }

  return data as T;
}

export const api = {
  // Status & auth
  status: () => request<PanelStatus>("/panel/api/status"),
  me: () => request<OwnerProfile>("/panel/api/me"),
  setup: (body: SetupRequest) =>
    request<OwnerProfile>("/panel/api/setup", {
      method: "POST",
      body: JSON.stringify(body),
    }),
  login: (body: LoginRequest) =>
    request<OwnerProfile>("/panel/api/login", {
      method: "POST",
      body: JSON.stringify(body),
    }),
  logout: () => request<void>("/panel/api/logout", { method: "POST" }),

  // Tunnels
  listTunnels: () => request<ActiveTunnel[]>("/panel/api/tunnels"),
  disconnectTunnel: (sessionId: string) =>
    request<void>(`/panel/api/tunnels/${encodeURIComponent(sessionId)}`, {
      method: "DELETE",
    }),

  // Subdomains
  listSubdomains: () => request<Subdomain[]>("/panel/api/subdomains"),
  createSubdomain: (body: CreateSubdomainRequest) =>
    request<Subdomain>("/panel/api/subdomains", {
      method: "POST",
      body: JSON.stringify(body),
    }),
  updateSubdomain: (id: string, policy: Policy | null) =>
    request<Subdomain>(`/panel/api/subdomains/${encodeURIComponent(id)}`, {
      method: "PUT",
      body: JSON.stringify({ policy }),
    }),
  deleteSubdomain: (id: string) =>
    request<void>(`/panel/api/subdomains/${encodeURIComponent(id)}`, {
      method: "DELETE",
    }),

  // Custom domains
  listDomains: () => request<CustomDomain[]>("/panel/api/domains"),
  createDomain: (body: CreateDomainRequest) =>
    request<CustomDomain>("/panel/api/domains", {
      method: "POST",
      body: JSON.stringify(body),
    }),
  verifyDomain: (id: string) =>
    request<CustomDomain>(
      `/panel/api/domains/${encodeURIComponent(id)}/verify`,
      { method: "POST" },
    ),
  deleteDomain: (id: string) =>
    request<void>(`/panel/api/domains/${encodeURIComponent(id)}`, {
      method: "DELETE",
    }),

  // Static TCP ports
  listTcpPorts: () => request<TcpPort[]>("/panel/api/tcp"),
  createTcpPort: (body: CreateTcpPortRequest) =>
    request<TcpPort>("/panel/api/tcp", {
      method: "POST",
      body: JSON.stringify(body),
    }),
  deleteTcpPort: (id: string) =>
    request<void>(`/panel/api/tcp/${encodeURIComponent(id)}`, {
      method: "DELETE",
    }),

  // Unified policies
  listPolicies: () => request<PoliciesOverview>("/panel/api/policies"),
  updatePolicy: (kind: PolicyTargetKind, id: string, policy: Policy | null) =>
    request<unknown>(
      `/panel/api/policies/${encodeURIComponent(kind)}/${encodeURIComponent(id)}`,
      {
        method: "PUT",
        body: JSON.stringify({ policy }),
      },
    ),

  // API tokens
  listTokens: () => request<ApiToken[]>("/panel/api/tokens"),
  createToken: (body: CreateTokenRequest) =>
    request<CreatedTokenResponse>("/panel/api/tokens", {
      method: "POST",
      body: JSON.stringify(body),
    }),
  revokeToken: (id: string) =>
    request<void>(`/panel/api/tokens/${encodeURIComponent(id)}`, {
      method: "DELETE",
    }),

  // Device approval
  listDeviceCodes: () => request<DeviceCodeRecord[]>("/panel/api/device"),
  approveDevice: (userCode: string) =>
    request<ApiToken>("/panel/api/device/approve", {
      method: "POST",
      body: JSON.stringify({ user_code: userCode }),
    }),
  denyDevice: (userCode: string) =>
    request<void>("/panel/api/device/deny", {
      method: "POST",
      body: JSON.stringify({ user_code: userCode }),
    }),
  approveOauth: (body: {
    client_id: string;
    redirect_uri: string;
    code_challenge: string;
    code_challenge_method: string;
    state?: string | null;
    device_name?: string | null;
  }) =>
    request<{ redirect_to: string }>("/panel/api/oauth/approve", {
      method: "POST",
      body: JSON.stringify(body),
    }),

  // Settings
  getSettings: () => request<ServerSettings>("/panel/api/settings"),
  updateSettings: (body: UpdateSettingsRequest) =>
    request<ServerSettings>("/panel/api/settings", {
      method: "PUT",
      body: JSON.stringify(body),
    }),
};

/** Computes lowercase hex SHA-256 of a string for Basic Auth policies. */
export async function sha256Hex(input: string): Promise<string> {
  const bytes = new TextEncoder().encode(input);
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(1)} ${units[unit]}`;
}

export function formatTimestamp(unixSecs: number | null | undefined): string {
  if (!unixSecs) return "—";
  return new Date(unixSecs * 1000).toLocaleString();
}
