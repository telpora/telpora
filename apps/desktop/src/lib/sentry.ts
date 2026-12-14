import * as Sentry from "@sentry/react";

const DEFAULT_DESKTOP_SENTRY_DSN =
  "https://9fd0b0c6d781c337c2611b5e4a0a19b3@o4512568350343168.ingest.us.sentry.io/4512568379572224";

const CRASH_STORAGE_KEY = "telpora-crash-reporting";

function scrubTelporaTokens(input: string): string {
  return input.replace(/\btlp_(usr|ci|mcp|srv|rfr)_[A-Za-z0-9_-]+/g, "[REDACTED_TOKEN]");
}

export function isSentryCrashReportingEnabled(): boolean {
  try {
    return localStorage.getItem(CRASH_STORAGE_KEY) !== "false";
  } catch {
    return true;
  }
}

export function setSentryCrashReporting(enabled: boolean): void {
  try {
    localStorage.setItem(CRASH_STORAGE_KEY, enabled ? "true" : "false");
  } catch {
    // ignore storage errors
  }
}

let initialized = false;

export function initDesktopSentry(): void {
  if (initialized) return;
  const dsn = (import.meta.env.VITE_SENTRY_DSN as string | undefined)?.trim() || DEFAULT_DESKTOP_SENTRY_DSN;
  if (!dsn) return;

  initialized = true;
  Sentry.init({
    dsn,
    release: `telpora-desktop@${__TELPORA_VERSION__}`,
    environment: import.meta.env.DEV ? "development" : "production",
    integrations: [Sentry.browserTracingIntegration()],
    tracesSampleRate: import.meta.env.DEV ? 1.0 : 0.1,
    beforeSend(event) {
      if (!isSentryCrashReportingEnabled()) {
        return null;
      }
      if (event.message) {
        event.message = scrubTelporaTokens(event.message);
      }
      if (event.exception?.values) {
        for (const exc of event.exception.values) {
          if (exc.value) {
            exc.value = scrubTelporaTokens(exc.value);
          }
        }
      }
      return event;
    },
    beforeSendTransaction(event) {
      if (!isSentryCrashReportingEnabled()) {
        return null;
      }
      if (event.transaction) {
        event.transaction = scrubTelporaTokens(event.transaction);
      }
      return event;
    },
  });
}

export { Sentry };
