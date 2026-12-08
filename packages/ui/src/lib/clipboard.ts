let customClipboardWriter: ((text: string) => Promise<void>) | null = null;

/**
 * Registers a native clipboard writer (e.g. Tauri's clipboard-manager plugin) so shared
 * UI controls like `CopyButton` and `SecretInput` work reliably across WKWebView,
 * WebKitGTK, and WebView2 without async transient-activation failures.
 */
export function registerClipboardWriter(writer: ((text: string) => Promise<void>) | null): void {
  customClipboardWriter = writer;
}

export async function writeClipboardText(text: string): Promise<void> {
  if (customClipboardWriter) {
    await customClipboardWriter(text);
    return;
  }
  await navigator.clipboard.writeText(text);
}
