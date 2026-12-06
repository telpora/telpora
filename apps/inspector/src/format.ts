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
      return "bg-emerald-500/12 text-emerald-700 dark:text-emerald-400";
    case "POST":
      return "bg-[var(--brand-accent-soft)] text-foreground dark:text-[var(--brand-accent)]";
    case "PUT":
    case "PATCH":
      return "bg-amber-500/12 text-amber-700 dark:text-amber-400";
    case "DELETE":
      return "bg-red-500/12 text-red-700 dark:text-red-400";
    default:
      return "bg-muted text-muted-foreground";
  }
}

export function statusBadgeClass(status: number): string {
  if (status >= 200 && status < 300) {
    return "bg-emerald-500/12 text-emerald-700 dark:text-emerald-400";
  }
  if (status >= 300 && status < 400) {
    return "bg-blue-500/12 text-blue-700 dark:text-blue-400";
  }
  if (status >= 400 && status < 500) {
    return "bg-amber-500/12 text-amber-700 dark:text-amber-400";
  }
  if (status >= 500) {
    return "bg-red-500/12 text-red-700 dark:text-red-400";
  }
  return "bg-muted text-muted-foreground";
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
