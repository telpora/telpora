import { listenEvent, type ThemeChangedPayload } from "./ipc";

export type ThemePreference = "system" | "light" | "dark";
export type ResolvedTheme = "light" | "dark";

const THEME_STORAGE_KEY = "telpora-desktop-theme";

export function normalizeThemePreference(raw?: string | null): ThemePreference {
  const val = raw?.trim().toLowerCase();
  if (val === "light" || val === "dark" || val === "system") {
    return val;
  }
  return "system";
}

export function getSavedThemePreference(): ThemePreference {
  if (typeof window === "undefined") return "system";
  try {
    return normalizeThemePreference(localStorage.getItem(THEME_STORAGE_KEY));
  } catch {
    return "system";
  }
}

export function resolveThemePreference(pref: ThemePreference): ResolvedTheme {
  if (pref === "light" || pref === "dark") {
    return pref;
  }
  if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
    return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  }
  return "dark";
}

export function applyDomTheme(
  pref: ThemePreference,
  resolvedOverride?: ResolvedTheme,
): ResolvedTheme {
  const resolved = resolvedOverride ?? resolveThemePreference(pref);
  if (typeof document !== "undefined") {
    document.documentElement.classList.toggle("dark", resolved === "dark");
  }
  try {
    localStorage.setItem(THEME_STORAGE_KEY, pref);
  } catch {
    // ignore storage errors
  }
  return resolved;
}

export function applySurfaceOpacityClass(supportsVibrancy: boolean): void {
  if (typeof document === "undefined") return;
  document.documentElement.classList.toggle("platform-opaque", !supportsVibrancy);
}

/** Subscribes to OS `prefers-color-scheme`, `storage`, and Tauri `theme://changed` broadcasts. */
export function subscribeThemeChanges(
  getPreference: () => ThemePreference,
  onUpdate: (preference: ThemePreference, resolved: ResolvedTheme) => void,
): () => void {
  let active = true;
  let unlistenTauri: (() => void) | null = null;

  void listenEvent<ThemeChangedPayload>("theme://changed", (payload) => {
    if (!active) return;
    const pref = normalizeThemePreference(payload.preference);
    const resolved = applyDomTheme(pref, payload.resolved);
    if (typeof payload.supportsVibrancy === "boolean") {
      applySurfaceOpacityClass(payload.supportsVibrancy);
    }
    onUpdate(pref, resolved);
  }).then((unlisten) => {
    if (active) {
      unlistenTauri = unlisten;
    } else {
      unlisten();
    }
  });

  const media =
    typeof window !== "undefined" && typeof window.matchMedia === "function"
      ? window.matchMedia("(prefers-color-scheme: dark)")
      : null;

  const onMediaChange = () => {
    if (!active) return;
    const current = getPreference();
    if (current === "system") {
      const resolved = applyDomTheme("system");
      onUpdate("system", resolved);
    }
  };

  const onStorage = (evt: StorageEvent) => {
    if (!active || evt.key !== THEME_STORAGE_KEY) return;
    const nextPref = normalizeThemePreference(evt.newValue);
    const resolved = applyDomTheme(nextPref);
    onUpdate(nextPref, resolved);
  };

  media?.addEventListener("change", onMediaChange);
  window.addEventListener("storage", onStorage);

  return () => {
    active = false;
    unlistenTauri?.();
    media?.removeEventListener("change", onMediaChange);
    window.removeEventListener("storage", onStorage);
  };
}
