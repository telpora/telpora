/** Lightweight runtime OS detection for native titlebar clearance, shortcuts, and surface fallback. */

const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
const plat = typeof navigator !== "undefined" ? navigator.platform : "";

export const isMac = /mac/i.test(plat) || /macintosh|mac os x/i.test(ua);
export const isLinux = !isMac && (/linux/i.test(plat) || /linux/i.test(ua));
export const isWindows = !isMac && !isLinux;

export const DEFAULT_GLOBAL_SHORTCUT = "Alt+Shift+T";

export function formatShortcut(key: string): string {
  return isMac ? `⌘${key}` : `Ctrl+${key}`;
}

/**
 * Converts a Tauri global shortcut string (e.g. `"Alt+Shift+T"`, `"CommandOrControl+Alt+K"`)
 * into OS-native display symbols (e.g. `["⌥", "⇧", "T"]` on macOS, `["Alt", "Shift", "T"]` on Win/Linux).
 */
export function formatShortcutParts(shortcut: string): string[] {
  const trimmed = shortcut.trim();
  if (!trimmed) return [];
  return trimmed
    .split("+")
    .map((raw) => raw.trim())
    .filter(Boolean)
    .map((part) => {
      const lower = part.toLowerCase();
      if (isMac) {
        if (lower === "commandorcontrol" || lower === "cmdorctrl" || lower === "command" || lower === "cmd" || lower === "super" || lower === "meta") {
          return "⌘";
        }
        if (lower === "control" || lower === "ctrl") return "⌃";
        if (lower === "alt" || lower === "option" || lower === "opt") return "⌥";
        if (lower === "shift") return "⇧";
      } else {
        if (lower === "commandorcontrol" || lower === "cmdorctrl" || lower === "control" || lower === "ctrl") {
          return "Ctrl";
        }
        if (lower === "super" || lower === "meta" || lower === "command" || lower === "cmd") {
          return isWindows ? "Win" : "Super";
        }
        if (lower === "alt" || lower === "option" || lower === "opt") return "Alt";
        if (lower === "shift") return "Shift";
      }
      if (lower === "space") return isMac ? "␣" : "Space";
      if (lower === "escape" || lower === "esc") return isMac ? "⎋" : "Esc";
      if (lower === "backspace") return isMac ? "⌫" : "Bksp";
      if (lower === "enter" || lower === "return") return isMac ? "↵" : "Enter";
      if (lower === "arrowup" || lower === "up") return "↑";
      if (lower === "arrowdown" || lower === "down") return "↓";
      if (lower === "arrowleft" || lower === "left") return "←";
      if (lower === "arrowright" || lower === "right") return "→";
      return part.length === 1 ? part.toUpperCase() : part;
    });
}

const CODE_KEY_MAP: Record<string, string> = {
  Space: "Space",
  Minus: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Semicolon: ";",
  Quote: "'",
  Backquote: "`",
  Comma: ",",
  Period: ".",
  Slash: "/",
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  Enter: "Enter",
  Tab: "Tab",
};

/**
 * Converts a DOM `KeyboardEvent` into a Tauri global shortcut accelerator string using `e.code`
 * so macOS Option dead-key characters (e.g. `⌥⇧T` -> `"ˇ"`) never corrupt the recorded shortcut.
 * Returns `null` if no non-modifier key or no modifier is pressed.
 */
export function keyboardEventToShortcut(e: KeyboardEvent): string | null {
  const modifiers: string[] = [];
  if (e.metaKey) modifiers.push(isMac ? "CommandOrControl" : "Super");
  if (e.ctrlKey) modifiers.push(isMac ? "Control" : "CommandOrControl");
  if (e.altKey) modifiers.push("Alt");
  if (e.shiftKey) modifiers.push("Shift");

  if (modifiers.length === 0) return null;

  let key: string | null = null;
  if (/^Key([A-Z])$/.test(e.code)) {
    key = e.code.slice(3);
  } else if (/^Digit([0-9])$/.test(e.code)) {
    key = e.code.slice(5);
  } else if (/^F([1-9]|1[0-2])$/.test(e.code)) {
    key = e.code;
  } else if (CODE_KEY_MAP[e.code]) {
    key = CODE_KEY_MAP[e.code];
  }

  if (!key) return null;
  return [...modifiers, key].join("+");
}

export function applyPlatformClasses(): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  root.classList.toggle("platform-macos", isMac);
  root.classList.toggle("platform-linux", isLinux);
  root.classList.toggle("platform-windows", isWindows);
}
