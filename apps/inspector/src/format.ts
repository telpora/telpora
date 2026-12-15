import type { CapturedRequest } from "./types";

export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "—";
  if (ms < 1) return "<1ms";
  if (ms < 1000) return `${Math.round(ms)}ms`;
  return `${(ms / 1000).toFixed(2)}s`;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export function formatTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return date.toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

export function methodBadgeClass(method: string): string {
  switch (method.toUpperCase()) {
    case "GET":
      return "bg-success-soft text-success";
    case "POST":
      return "bg-info-soft text-info";
    case "PUT":
    case "PATCH":
      return "bg-warning-soft text-warning";
    case "DELETE":
      return "bg-destructive-soft text-destructive";
    default:
      return "bg-surface-recessed text-text-secondary";
  }
}

export function statusBadgeClass(status: number): string {
  if (status >= 200 && status < 300) {
    return "bg-success-soft text-success";
  }
  if (status >= 300 && status < 400) {
    return "bg-info-soft text-info";
  }
  if (status >= 400 && status < 500) {
    return "bg-warning-soft text-warning";
  }
  if (status >= 500) {
    return "bg-destructive-soft text-destructive";
  }
  return "bg-surface-recessed text-text-secondary";
}

export function tryFormatJson(raw: string): { isJson: boolean; formatted: string } {
  const trimmed = raw.trim();
  if (!trimmed) return { isJson: false, formatted: "" };
  const first = trimmed[0];
  if (first !== "{" && first !== "[") {
    return { isJson: false, formatted: raw };
  }
  try {
    const parsed: unknown = JSON.parse(trimmed);
    return { isJson: true, formatted: JSON.stringify(parsed, null, 2) };
  } catch {
    return { isJson: false, formatted: raw };
  }
}

export function buildCurl(req: CapturedRequest): string {
  const fullPath = req.query ? `${req.path}?${req.query}` : req.path;
  const hostHeader = req.requestHeaders.find(([k]) => k.toLowerCase() === "host")?.[1];
  const origin = hostHeader ? `http://${hostHeader}` : "http://127.0.0.1";
  const parts = [`curl -X ${req.method} '${origin}${fullPath}'`];

  for (const [k, v] of req.requestHeaders) {
    const lower = k.toLowerCase();
    if (lower === "host" || lower === "content-length") continue;
    parts.push(`  -H '${k}: ${v.replaceAll("'", "'\\''")}'`);
  }

  if (req.requestBody) {
    parts.push(`  --data-raw '${req.requestBody.replaceAll("'", "'\\''")}'`);
  }

  return parts.join(" \\\n");
}
