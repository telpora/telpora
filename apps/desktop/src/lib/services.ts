import type { DiscoveredService, ManagedTunnel } from "@telpora/shared";

export const SOURCE_LABELS: Record<string, string> = {
  localhost: "Localhost",
  lerd: "Lerd",
  yerd: "Yerd",
  herd: "Herd",
  valet: "Valet",
  flock: "Flock",
  ddev: "DDEV",
  lando: "Lando",
  localwp: "LocalWP",
  devkinsta: "DevKinsta",
  servbay: "ServBay",
  laragon: "Laragon",
  flyenv: "FlyEnv",
  mamp: "MAMP",
  xampp: "XAMPP",
  homebrew: "Homebrew",
  warden: "Warden",
  caddy: "Caddy",
  orbstack: "OrbStack",
  docker_compose: "Docker Compose",
};

export function formatSourceLabel(source: string): string {
  const clean = source.trim().toLowerCase();
  if (!clean) return "Local";
  if (SOURCE_LABELS[clean]) return SOURCE_LABELS[clean];
  return clean
    .replace(/[_-]+/g, " ")
    .replace(/\b\w/g, (c) => c.toUpperCase());
}

export function isPortBasedSource(source: string): boolean {
  const s = source.trim().toLowerCase();
  return s === "localhost" || s === "docker_compose";
}

export function normalizeTargetUrl(raw: string): string {
  return raw.trim().replace(/\/+$/, "").toLowerCase();
}

export function matchesServiceTunnel(
  svc: DiscoveredService,
  tunnel: ManagedTunnel,
): boolean {
  const svcNorm = normalizeTargetUrl(svc.target_url);
  if (svcNorm && normalizeTargetUrl(tunnel.local_target) === svcNorm) {
    return true;
  }
  if (isPortBasedSource(svc.source) && svc.port != null) {
    return (
      tunnel.local_target.endsWith(`:${svc.port}`) ||
      tunnel.local_target === String(svc.port)
    );
  }
  return false;
}

/**
 * Sorts discovered services with active/non-paused entries first and paused entries last,
 * preserving relative order within each group.
 */
export function sortDiscoveredServices(services: DiscoveredService[]): DiscoveredService[] {
  return [...services].sort((a, b) => {
    const aPaused = a.paused ? 1 : 0;
    const bPaused = b.paused ? 1 : 0;
    if (aPaused !== bPaused) return aPaused - bPaused;
    return 0;
  });
}

/**
 * Shortens `/Users/<name>/...` and `/home/<name>/...` paths to `~/...` for scannable subtitles.
 */
export function formatCompactPath(rawPath?: string | null): string | null {
  if (!rawPath) return null;
  const trimmed = rawPath.trim();
  if (!trimmed) return null;
  return trimmed
    .replace(/^\/Users\/[^/]+/, "~")
    .replace(/^\/home\/[^/]+/, "~");
}

/**
 * Extracts meaningful secondary detail (e.g. `laravel`, `wordpress`, `Nginx`, `Vite`) from `hint`
 * while stripping provider/HTTPS/Paused tokens that are already shown as badges on the title row.
 */
export function extractServiceDetail(svc: DiscoveredService): string | null {
  const raw = svc.hint?.trim();
  if (!raw) return null;
  if (isPortBasedSource(svc.source)) {
    return raw;
  }
  const parenMatch = raw.match(/\(([^)]+)\)/);
  if (!parenMatch) {
    const providerLabel = formatSourceLabel(svc.source).toLowerCase();
    return raw.toLowerCase() === providerLabel ? null : raw;
  }
  const tokens = parenMatch[1]
    .split("·")
    .map((t) => t.trim())
    .filter((t) => {
      const lower = t.toLowerCase();
      return lower.length > 0 && lower !== "https" && lower !== "http" && lower !== "paused";
    });
  return tokens.length > 0 ? tokens.join(" · ") : null;
}
