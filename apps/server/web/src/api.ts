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

/** Pure-JS RFC 6234 SHA-256 fallback for non-HTTPS LAN origins where `crypto.subtle` is undefined (`FE-M6`). */
function sha256Fallback(bytes: Uint8Array): string {
  const K = new Uint32Array([
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
  ]);
  const H = new Uint32Array([
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
  ]);
  const bitLen = bytes.length * 8;
  const paddedLen = Math.ceil((bytes.length + 9) / 64) * 64;
  const padded = new Uint8Array(paddedLen);
  padded.set(bytes);
  padded[bytes.length] = 0x80;
  const view = new DataView(padded.buffer);
  view.setUint32(paddedLen - 8, Math.floor(bitLen / 0x100000000), false);
  view.setUint32(paddedLen - 4, bitLen >>> 0, false);

  const W = new Uint32Array(64);
  for (let offset = 0; offset < paddedLen; offset += 64) {
    for (let i = 0; i < 16; i++) W[i] = view.getUint32(offset + i * 4, false);
    for (let i = 16; i < 64; i++) {
      const s0 = ((W[i - 15] >>> 7) | (W[i - 15] << 25)) ^ ((W[i - 15] >>> 18) | (W[i - 15] << 14)) ^ (W[i - 15] >>> 3);
      const s1 = ((W[i - 2] >>> 17) | (W[i - 2] << 15)) ^ ((W[i - 2] >>> 19) | (W[i - 2] << 13)) ^ (W[i - 2] >>> 10);
      W[i] = (W[i - 16] + s0 + W[i - 7] + s1) >>> 0;
    }
    let [a, b, c, d, e, f, g, h] = H;
    for (let i = 0; i < 64; i++) {
      const S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7));
      const ch = (e & f) ^ (~e & g);
      const temp1 = (h + S1 + ch + K[i] + W[i]) >>> 0;
      const S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
      const maj = (a & b) ^ (a & c) ^ (b & c);
      const temp2 = (S0 + maj) >>> 0;
      h = g; g = f; f = e; e = (d + temp1) >>> 0;
      d = c; c = b; b = a; a = (temp1 + temp2) >>> 0;
    }
    H[0] = (H[0] + a) >>> 0; H[1] = (H[1] + b) >>> 0; H[2] = (H[2] + c) >>> 0; H[3] = (H[3] + d) >>> 0;
    H[4] = (H[4] + e) >>> 0; H[5] = (H[5] + f) >>> 0; H[6] = (H[6] + g) >>> 0; H[7] = (H[7] + h) >>> 0;
  }
  return Array.from(H)
    .map((w) => w.toString(16).padStart(8, "0"))
    .join("");
}

/** Computes lowercase hex SHA-256 of a string for Basic Auth policies. */
export async function sha256Hex(input: string): Promise<string> {
  const bytes = new TextEncoder().encode(input);
  if (typeof crypto !== "undefined" && crypto.subtle) {
    const digest = await crypto.subtle.digest("SHA-256", bytes);
    return Array.from(new Uint8Array(digest))
      .map((b) => b.toString(16).padStart(2, "0"))
      .join("");
  }
  return sha256Fallback(bytes);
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
