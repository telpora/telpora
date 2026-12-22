import { useEffect, useRef, useState } from "react";
import {
  ArrowClockwiseIcon,
  ArrowCounterClockwiseIcon,
  CheckIcon,
  CopyIcon,
  FolderOpenIcon,
  PaintBrushIcon,
  SlidersHorizontalIcon,
  TerminalWindowIcon,
  WrenchIcon,
} from "@phosphor-icons/react";
import type { CliInstallStatus, DaemonHealth } from "@telpora/shared";
import {
  AlertBanner,
  Button,
  SectionCard,
  SettingRow,
  StatusBadge,
  Switch,
  toast,
} from "@telpora/ui";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import {
  ipc,
  openExternalUrl,
  writeClipboardText,
  type DesktopPrefs,
  type UpdateCheckResult,
} from "../../lib/ipc";
import {
  DEFAULT_GLOBAL_SHORTCUT,
  formatShortcutParts,
  isMac,
  keyboardEventToShortcut,
} from "../../lib/platform";
import type { ThemePreference } from "../../lib/theme";

const THEME_OPTIONS: Array<{ value: ThemePreference; label: string }> = [
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
  { value: "system", label: "System" },
];

function ShortcutKeycaps({ shortcut }: { shortcut: string }) {
  const parts = formatShortcutParts(shortcut);
  if (parts.length === 0) {
    return <span className="text-xs text-text-muted">Not set</span>;
  }
  return (
    <span className="inline-flex items-center gap-0.5">
      {parts.map((part, idx) => (
        <kbd
          key={`${part}-${idx}`}
          className="inline-flex min-w-[22px] items-center justify-center rounded-md border border-border-subtle bg-surface-recessed px-1.5 py-0.5 font-mono text-[12px] font-medium leading-none text-text-heading shadow-[0_1px_0_rgba(0,0,0,0.06)]"
        >
          {part}
        </kbd>
      ))}
    </span>
  );
}

function ShortcutRecorder({
  value,
  onChange,
}: {
  value: string;
  onChange: (next: string) => Promise<void>;
}) {
  const [recording, setRecording] = useState(false);
  const [saving, setSaving] = useState(false);
  const btnRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    if (!recording) return;

    const handleKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();

      if (e.key === "Escape") {
        setRecording(false);
        return;
      }

      if ((e.key === "Backspace" || e.key === "Delete") && !e.metaKey && !e.ctrlKey && !e.altKey) {
        setRecording(false);
        setSaving(true);
        void onChange("")
          .then(() => toast.success("Global shortcut disabled."))
          .catch((err) => toast.error(String(err)))
          .finally(() => setSaving(false));
        return;
      }

      const combo = keyboardEventToShortcut(e);
      if (!combo) return;

      setRecording(false);
      setSaving(true);
      void onChange(combo)
        .then(() => {
          const label = formatShortcutParts(combo).join(isMac ? "" : "+");
          toast.success(`Global shortcut updated to ${label}.`);
        })
        .catch((err) => toast.error(String(err)))
        .finally(() => setSaving(false));
    };

    const handleBlur = () => setRecording(false);

    window.addEventListener("keydown", handleKeyDown, true);
    window.addEventListener("blur", handleBlur);
    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
      window.removeEventListener("blur", handleBlur);
    };
  }, [recording, onChange]);

  const isCustom = value.trim() !== DEFAULT_GLOBAL_SHORTCUT;

  return (
    <div className="flex items-center gap-1.5">
      <button
        ref={btnRef}
        type="button"
        disabled={saving}
        onClick={() => setRecording((r) => !r)}
        title={
          recording
            ? "Press your new shortcut (Esc to cancel, Backspace to clear)"
            : "Click to record a new global shortcut"
        }
        className={`inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 text-xs transition-all ${
          recording
            ? "border-brand-accent bg-brand-accent/10 text-text-heading ring-2 ring-brand-accent/30"
            : "border-border-subtle bg-background hover:bg-surface-hover"
        }`}
      >
        {recording ? (
          <span className="animate-pulse font-medium text-text-heading">Press keys…</span>
        ) : (
          <ShortcutKeycaps shortcut={value} />
        )}
      </button>
      {isCustom ? (
        <Button
          size="icon-xs"
          variant="ghost"
          disabled={saving}
          title={`Reset to default (${formatShortcutParts(DEFAULT_GLOBAL_SHORTCUT).join(isMac ? "" : "+")})`}
          aria-label="Reset global shortcut to default"
          onClick={() => {
            setSaving(true);
            void onChange(DEFAULT_GLOBAL_SHORTCUT)
              .then(() => toast.success("Global shortcut reset to default."))
              .catch((err) => toast.error(String(err)))
              .finally(() => setSaving(false));
          }}
        >
          <ArrowCounterClockwiseIcon size={13} />
        </Button>
      ) : null}
    </div>
  );
}

function ThemePreview({ mode }: { mode: "light" | "dark" }) {
  const isDark = mode === "dark";
  return (
    <div
      aria-hidden="true"
      className={`flex h-20 gap-2 overflow-hidden rounded-lg border p-2 ${
        isDark
          ? "border-white/10 bg-[#141414]"
          : "border-black/8 bg-[#f4f4f5]"
      }`}
    >
      <div
        className={`flex w-1/4 shrink-0 flex-col gap-1.5 rounded-md p-1.5 ${
          isDark ? "bg-[#1f1f1f]" : "bg-white"
        }`}
      >
        <span className="mb-0.5 size-2 shrink-0 rounded-full bg-[#c4e58a]" />
        <span
          className={`h-1.5 rounded-full ${
            isDark ? "bg-white/20" : "bg-black/15"
          }`}
        />
        <span
          className={`h-1 w-3/4 rounded-full ${
            isDark ? "bg-white/10" : "bg-black/10"
          }`}
        />
        <span
          className={`h-1 w-3/4 rounded-full ${
            isDark ? "bg-white/10" : "bg-black/10"
          }`}
        />
      </div>
      <div className="flex min-w-0 flex-1 flex-col gap-1.5 py-0.5">
        <span
          className={`h-1.5 w-3/5 shrink-0 rounded-full ${
            isDark ? "bg-white/30" : "bg-black/25"
          }`}
        />
        <div className="grid flex-1 grid-cols-2 gap-1.5">
          <span
            className={`rounded-md ${isDark ? "bg-[#1f1f1f]" : "bg-white"}`}
          />
          <span
            className={`rounded-md ${isDark ? "bg-[#1f1f1f]" : "bg-white"}`}
          />
        </div>
        <span
          className={`h-3.5 shrink-0 rounded-md ${
            isDark ? "bg-[#1f1f1f]" : "bg-white"
          }`}
        />
      </div>
    </div>
  );
}

export interface GeneralSettingsProps {
  health: DaemonHealth | null;
  cliStatus: CliInstallStatus | null;
  prefs: DesktopPrefs | null;
  themePreference: ThemePreference;
  autostart: boolean;
  onAutostartChanged: (next: boolean) => void;
  onThemePreferenceChange: (pref: ThemePreference) => void;
  onUpdatePrefs: (patch: Partial<DesktopPrefs>) => Promise<void>;
  onCliStatusChanged: (next: CliInstallStatus) => void;
  onHydrate: () => Promise<void>;
}

export function GeneralSettings({
  health,
  cliStatus,
  prefs,
  themePreference,
  autostart,
  onAutostartChanged,
  onThemePreferenceChange,
  onUpdatePrefs,
  onCliStatusChanged,
  onHydrate,
}: GeneralSettingsProps) {
  const [busy, setBusy] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [pendingUpdate, setPendingUpdate] = useState<Update | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [downloadProgress, setDownloadProgress] = useState<string | null>(null);

  const handleRestart = async () => {
    setBusy(true);
    try {
      await ipc.restartDaemon();
      await onHydrate();
      toast.success("Telpora restarted");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleCopyDiagnostics = async () => {
    try {
      const bundle = await ipc.buildDiagnosticsBundle();
      await writeClipboardText(bundle);
      toast.success("Diagnostics copied to clipboard");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  const handleOpenLogsFolder = async () => {
    try {
      await ipc.openLogsFolder();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div className="space-y-5">
      {health && !health.ok ? (
        <AlertBanner
          variant="warning"
          title="Background service is offline"
          description="Restart to restore active tunnels and local traffic capture."
          action={
            <Button size="xs" variant="outline" disabled={busy} onClick={() => void handleRestart()}>
              <ArrowClockwiseIcon size={13} />
              Restart
            </Button>
          }
        />
      ) : null}

      {/* Appearance — Openship-style visual theme cards */}
      <SectionCard
        icon={<PaintBrushIcon weight="duotone" />}
        title="Appearance"
        description="Choose how Telpora looks on your desktop."
      >
        <fieldset className="grid grid-cols-1 gap-3 sm:grid-cols-3">
          <legend className="sr-only">Appearance</legend>
          {THEME_OPTIONS.map((opt) => {
            const selected = themePreference === opt.value;
            return (
              <label key={opt.value} className="min-w-0 cursor-pointer">
                <input
                  type="radio"
                  name="telpora-theme"
                  value={opt.value}
                  checked={selected}
                  onChange={() => onThemePreferenceChange(opt.value)}
                  className="peer sr-only"
                />
                <div
                  className={`rounded-xl border p-2.5 transition-all peer-focus-visible:ring-2 peer-focus-visible:ring-ring ${
                    selected
                      ? "border-foreground/25 bg-surface-active"
                      : "border-transparent bg-card-nested hover:bg-surface-hover"
                  }`}
                >
                  {opt.value === "system" ? (
                    <div className="relative overflow-hidden rounded-lg" aria-hidden="true">
                      <ThemePreview mode="light" />
                      <div className="absolute inset-0 [clip-path:inset(0_0_0_50%)]">
                        <ThemePreview mode="dark" />
                      </div>
                    </div>
                  ) : (
                    <ThemePreview mode={opt.value} />
                  )}
                  <div className="mt-2.5 flex items-center justify-between gap-2 px-1 text-[13px] font-medium text-text-heading">
                    <span>{opt.label}</span>
                    <CheckIcon
                      size={15}
                      weight="bold"
                      className={selected ? "text-foreground dark:text-brand-accent" : "invisible"}
                    />
                  </div>
                </div>
              </label>
            );
          })}
        </fieldset>
      </SectionCard>

      {/* Startup & Notifications */}
      <SectionCard
        flush
        icon={<SlidersHorizontalIcon weight="duotone" />}
        title="Preferences"
        description="Startup behavior, desktop alerts, and diagnostics."
      >
        <div className="divide-y divide-border-subtle">
          <SettingRow
            title="Start at Login"
            description={`Open Telpora silently in your ${isMac ? "menu bar" : "system tray"} when you sign in.`}
            control={
              <Switch
                checked={autostart}
                aria-label="Start at login"
                onCheckedChange={async (checked) => {
                  const res = await ipc.setAutostartEnabled(checked).catch(() => autostart);
                  onAutostartChanged(res);
                }}
              />
            }
          />
          {prefs ? (
            <>
              <SettingRow
                title="Global Shortcut"
                description={`Toggle Telpora from anywhere. Click to remap, or press ${isMac ? "⌫" : "Backspace"} while recording to disable.`}
                control={
                  <ShortcutRecorder
                    value={prefs.global_shortcut}
                    onChange={(next) => onUpdatePrefs({ global_shortcut: next })}
                  />
                }
              />
              <SettingRow
                title="Desktop Notifications"
                description="Notify on paused breakpoints, 5xx spikes, and unexpected disconnects."
                control={
                  <Switch
                    checked={prefs.notifications_enabled}
                    aria-label="Desktop notifications"
                    onCheckedChange={(checked) =>
                      void onUpdatePrefs({ notifications_enabled: checked })
                    }
                  />
                }
              />
              <SettingRow
                title="Anonymous Crash Reports"
                description="Send anonymous crash reports to help improve Telpora. Secrets are never included."
                control={
                  <Switch
                    checked={prefs.crash_reporting}
                    aria-label="Anonymous crash reports"
                    onCheckedChange={(checked) =>
                      void onUpdatePrefs({ crash_reporting: checked })
                    }
                  />
                }
              />
            </>
          ) : null}
        </div>
      </SectionCard>

      {/* Command Line Tool */}
      <SectionCard
        flush
        icon={<TerminalWindowIcon weight="duotone" />}
        title="Command Line Tool"
        description="Use Telpora directly from your terminal alongside the desktop app."
      >
        <SettingRow
          title={
            <>
              CLI Command (<code className="font-mono text-xs">telpora</code>)
            </>
          }
          description={
            cliStatus?.state === "installed"
              ? `Installed at ${cliStatus.link_path}${cliStatus.in_path ? "" : " (add its folder to PATH)"}`
              : cliStatus?.state === "outdated"
                ? `Outdated CLI link at ${cliStatus.link_path}. Reinstall to update.`
                : cliStatus?.state === "standalone_detected"
                  ? `External CLI detected at ${cliStatus.existing_path}.`
                  : cliStatus?.state === "bundled_missing"
                    ? "Bundled CLI was not found in this app package."
                    : "Install the telpora command in your shell PATH."
          }
          badge={
            cliStatus?.state === "installed" ? (
              <StatusBadge status="active" label="Installed" />
            ) : undefined
          }
          control={
            cliStatus?.state === "installed" ? (
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  try {
                    const next = await ipc.uninstallCliFromPath();
                    onCliStatusChanged(next);
                    toast.success("CLI removed from PATH");
                  } catch (err) {
                    toast.error(err instanceof Error ? err.message : String(err));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                Uninstall
              </Button>
            ) : cliStatus?.state === "standalone_detected" ||
              cliStatus?.state === "bundled_missing" ? (
              <Button size="sm" variant="outline" disabled>
                External
              </Button>
            ) : (
              <Button
                size="sm"
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  try {
                    const next = await ipc.installCliToPath();
                    onCliStatusChanged(next);
                    toast.success("CLI installed to PATH");
                  } catch (err) {
                    toast.error(err instanceof Error ? err.message : String(err));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                {cliStatus?.state === "outdated" ? "Update CLI" : "Install to PATH"}
              </Button>
            )
          }
        />
      </SectionCard>

      {/* Updates & Troubleshooting */}
      <SectionCard
        flush
        icon={<WrenchIcon weight="duotone" />}
        title="Updates & Troubleshooting"
        description="Keep Telpora up to date or export logs when reporting an issue."
      >
        <div className="divide-y divide-border-subtle">
          <SettingRow
            title="App Updates"
            description={
              installingUpdate
                ? (downloadProgress ?? "Downloading update…")
                : pendingUpdate
                  ? `Version ${pendingUpdate.version} is ready to install.`
                  : updateInfo
                    ? updateInfo.update_available
                      ? `Version ${updateInfo.latest_version} is available.`
                      : `You’re up to date (v${updateInfo.current_version}).`
                    : health?.version
                      ? `Running v${health.version}. Check for newer releases.`
                      : "Check for Telpora Desktop updates."
            }
            control={
              pendingUpdate ? (
                <Button
                  size="sm"
                  disabled={installingUpdate}
                  onClick={async () => {
                    setInstallingUpdate(true);
                    setDownloadProgress("Downloading update…");
                    try {
                      let downloaded = 0;
                      let total = 0;
                      await pendingUpdate.downloadAndInstall((event) => {
                        if (event.event === "Started") {
                          total = event.data.contentLength ?? 0;
                          setDownloadProgress("Downloading update…");
                        } else if (event.event === "Progress") {
                          downloaded += event.data.chunkLength;
                          if (total > 0) {
                            const pct = Math.min(100, Math.round((downloaded / total) * 100));
                            setDownloadProgress(`Downloading update… ${pct}%`);
                          }
                        } else if (event.event === "Finished") {
                          setDownloadProgress("Installing and restarting…");
                        }
                      });
                      await relaunch();
                    } catch (err) {
                      toast.error(err instanceof Error ? err.message : String(err));
                      setInstallingUpdate(false);
                      setDownloadProgress(null);
                    }
                  }}
                >
                  {installingUpdate ? "Installing…" : "Install & Restart"}
                </Button>
              ) : (
                <div className="flex items-center gap-1.5">
                  {updateInfo?.update_available ? (
                    <Button
                      size="sm"
                      onClick={() =>
                        void openExternalUrl(
                          updateInfo.download_url ??
                            "https://github.com/telpora/telpora/releases/latest",
                        )
                      }
                    >
                      Download Update
                    </Button>
                  ) : null}
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={checkingUpdate}
                    onClick={async () => {
                      setCheckingUpdate(true);
                      try {
                        const ota = await check();
                        if (ota) {
                          setPendingUpdate(ota);
                          toast.success(`Version ${ota.version} is available`);
                        } else {
                          setPendingUpdate(null);
                          const fallback = await ipc.checkCliUpdate().catch(() => null);
                          if (fallback) {
                            setUpdateInfo(fallback);
                            if (!fallback.update_available) {
                              toast.success("You’re up to date");
                            }
                          } else {
                            toast.success("You’re up to date");
                          }
                        }
                      } catch {
                        const fallback = await ipc.checkCliUpdate().catch(() => null);
                        if (fallback) {
                          setUpdateInfo(fallback);
                        } else {
                          toast.error("Unable to check for updates right now");
                        }
                      } finally {
                        setCheckingUpdate(false);
                      }
                    }}
                  >
                    {checkingUpdate ? "Checking…" : "Check Now"}
                  </Button>
                </div>
              )
            }
          />

          <SettingRow
            title="Troubleshooting"
            description="Open log files, copy a diagnostics bundle, or restart local tunnels."
            control={
              <div className="flex flex-wrap items-center gap-1.5">
                <Button size="sm" variant="outline" onClick={() => void handleOpenLogsFolder()}>
                  <FolderOpenIcon size={14} />
                  Logs
                </Button>
                <Button size="sm" variant="outline" onClick={() => void handleCopyDiagnostics()}>
                  <CopyIcon size={14} />
                  Diagnostics
                </Button>
                <Button size="sm" variant="outline" disabled={busy} onClick={() => void handleRestart()}>
                  <ArrowClockwiseIcon size={14} />
                  Restart
                </Button>
              </div>
            }
          />
        </div>
      </SectionCard>
    </div>
  );
}
