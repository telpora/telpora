import { fromUtcDayTimestamp } from "./utils";

export function formatNumber(
  value: number | string | null | undefined,
  options: { decimals?: number; prefix?: string; suffix?: string } = {},
): string {
  if (value === null || value === undefined || value === "") return "—";
  const num = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(num)) return "—";

  const formatted = new Intl.NumberFormat("en-US", {
    minimumFractionDigits: options.decimals,
    maximumFractionDigits: options.decimals ?? 2,
  }).format(num);

  return `${options.prefix ?? ""}${formatted}${options.suffix ?? ""}`;
}

export function formatMoney(
  value: number | string | null | undefined,
  options: { currency?: string; minor?: boolean } = {},
): string {
  if (value === null || value === undefined || value === "") return "—";
  const raw = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(raw)) return "—";

  const amount = options.minor ? raw / 100 : raw;
  const currency = options.currency ?? "USD";

  try {
    return new Intl.NumberFormat("en-US", {
      style: "currency",
      currency,
    }).format(amount);
  } catch {
    return `${currency} ${amount.toFixed(2)}`;
  }
}

export function formatPercent(
  value: number | string | null | undefined,
  options: { fromFraction?: boolean; decimals?: number } = {},
): string {
  if (value === null || value === undefined || value === "") return "—";
  const num = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(num)) return "—";

  const pct = options.fromFraction ? num * 100 : num;
  return `${pct.toFixed(options.decimals ?? 1)}%`;
}

export function formatCompact(
  value: number | string | null | undefined,
): string {
  if (value === null || value === undefined || value === "") return "—";
  const num = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(num)) return "—";

  return new Intl.NumberFormat("en-US", {
    notation: "compact",
    maximumFractionDigits: 1,
  }).format(num);
}

export function formatBytes(
  value: number | string | null | undefined,
  options: { binary?: boolean } = {},
): string {
  if (value === null || value === undefined || value === "") return "—";
  const bytes = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(bytes)) return "—";
  if (bytes === 0) return "0 B";

  const base = options.binary ? 1024 : 1000;
  const units = options.binary
    ? ["B", "KiB", "MiB", "GiB", "TiB", "PiB"]
    : ["B", "KB", "MB", "GB", "TB", "PB"];
  const exponent = Math.min(
    Math.floor(Math.log(Math.abs(bytes)) / Math.log(base)),
    units.length - 1,
  );
  const scaled = bytes / base ** exponent;
  return `${scaled.toFixed(exponent === 0 ? 0 : 1)} ${units[exponent]}`;
}

export function formatDuration(
  value: number | string | null | undefined,
  options: { unit?: "s" | "ms" | "min" } = {},
): string {
  if (value === null || value === undefined || value === "") return "—";
  const num = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(num)) return "—";

  const unit = options.unit ?? "ms";
  if (unit === "ms") {
    if (num < 1000) return `${Math.round(num)}ms`;
    if (num < 60_000) return `${(num / 1000).toFixed(2)}s`;
    return `${(num / 60_000).toFixed(1)}m`;
  }
  if (unit === "s") {
    if (num < 60) return `${num.toFixed(1)}s`;
    if (num < 3600) return `${Math.floor(num / 60)}m ${Math.round(num % 60)}s`;
    return `${Math.floor(num / 3600)}h ${Math.floor((num % 3600) / 60)}m`;
  }
  return `${num.toFixed(1)}m`;
}

export function formatUtcDateTime(
  value: Date | string | number | null | undefined,
): string {
  if (value === null || value === undefined || value === "") return "—";
  const date = value instanceof Date ? value : fromUtcDayTimestamp(value);
  if (!date || Number.isNaN(date.getTime())) return "—";

  return new Intl.DateTimeFormat("en-US", {
    month: "short",
    day: "numeric",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
    timeZone: "UTC",
  }).format(date) + " UTC";
}

export function formatRelativeTime(
  value: Date | string | number | null | undefined,
): string {
  if (value === null || value === undefined || value === "") return "—";
  const date = value instanceof Date ? value : fromUtcDayTimestamp(value);
  if (!date || Number.isNaN(date.getTime())) return "—";

  const diffSeconds = Math.round((date.getTime() - Date.now()) / 1000);
  const abs = Math.abs(diffSeconds);
  const rtf = new Intl.RelativeTimeFormat("en", { numeric: "auto" });

  if (abs < 60) return rtf.format(diffSeconds, "second");
  if (abs < 3600) return rtf.format(Math.round(diffSeconds / 60), "minute");
  if (abs < 86400) return rtf.format(Math.round(diffSeconds / 3600), "hour");
  if (abs < 2_592_000) return rtf.format(Math.round(diffSeconds / 86400), "day");
  if (abs < 31_536_000) {
    return rtf.format(Math.round(diffSeconds / 2_592_000), "month");
  }
  return rtf.format(Math.round(diffSeconds / 31_536_000), "year");
}
