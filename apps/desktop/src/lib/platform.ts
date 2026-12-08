/** Lightweight runtime OS detection for native titlebar clearance, shortcuts, and surface fallback. */

const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
const plat = typeof navigator !== "undefined" ? navigator.platform : "";

export const isMac = /mac/i.test(plat) || /macintosh|mac os x/i.test(ua);
export const isLinux = !isMac && (/linux/i.test(plat) || /linux/i.test(ua));
export const isWindows = !isMac && !isLinux;

export function formatShortcut(key: string): string {
  return isMac ? `⌘${key}` : `Ctrl+${key}`;
}

export function applyPlatformClasses(): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  root.classList.toggle("platform-macos", isMac);
  root.classList.toggle("platform-linux", isLinux);
  root.classList.toggle("platform-windows", isWindows);
}
