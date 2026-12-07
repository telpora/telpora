import { useCallback, useEffect, useState } from "react";
import {
  ArrowClockwiseIcon,
  CheckCircleIcon,
  CloudArrowDownIcon,
  PowerIcon,
  TerminalWindowIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type {
  CliInstallStatus,
  DaemonHealth,
  DecoderSummary,
  ServiceStatus,
} from "@telpora/shared";
import {
  Badge,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  CodeBlock,
  CodeInput,
  PageHeader,
  StatusBadge,
  SwitchInput,
  TextInput,
  toast,
} from "@telpora/ui";
import { ipc, type DesktopPrefs, type UpdateCheckResult } from "../lib/ipc";

interface SettingsPageProps {
  health: DaemonHealth | null;
  cliStatus: CliInstallStatus | null;
  prefs: DesktopPrefs | null;
  initialDecoderToml?: string | null;
  onRefreshSystem: () => void;
}

const SAMPLE_DECODER_TOML = `name = "acme"
display_name = "Acme Webhooks"
category = "webhook"
header_match = "x-acme-event"
event_header = "x-acme-event"
delivery_id_header = "x-acme-delivery"
summary_json_paths = ["data.id", "status"]
`;

export function SettingsPage({
  health,
  cliStatus,
  prefs,
  initialDecoderToml,
  onRefreshSystem,
}: SettingsPageProps) {
  const [svcStatus, setSvcStatus] = useState<ServiceStatus | null>(null);
  const [autostart, setAutostart] = useState(false);
  const [logs, setLogs] = useState("");
  const [decoders, setDecoders] = useState<DecoderSummary[]>([]);
  const [decoderName, setDecoderName] = useState("acme");
  const [decoderToml, setDecoderToml] = useState(initialDecoderToml || SAMPLE_DECODER_TOML);
  const [updateCheck, setUpdateCheck] = useState<UpdateCheckResult | null>(null);
  const [localPrefs, setLocalPrefs] = useState<DesktopPrefs>(
    prefs ?? {
      notifications_enabled: true,
      notify_5xx: true,
      notify_breakpoints: true,
      notify_disconnects: true,
      global_shortcut: "CommandOrControl+Shift+T",
      onboarding_completed: true,
      theme: "system",
    },
  );

  useEffect(() => {
    if (prefs) setLocalPrefs(prefs);
  }, [prefs]);

  useEffect(() => {
    if (initialDecoderToml) setDecoderToml(initialDecoderToml);
  }, [initialDecoderToml]);

  const load = useCallback(async () => {
    const [svc, auto, logText, decs] = await Promise.all([
      ipc.getDaemonServiceStatus().catch(() => null),
      ipc.getAutostartEnabled().catch(() => false),
      ipc.readDaemonLogs(120).catch(() => ""),
      ipc.listDecoders().catch(() => []),
    ]);
    setSvcStatus(svc);
    setAutostart(auto);
    setLogs(logText);
    setDecoders(decs);
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const savePrefs = async (next: DesktopPrefs) => {
    setLocalPrefs(next);
    try {
      await ipc.saveDesktopPrefs(next);
      onRefreshSystem();
    } catch (err) {
      toast.error(String(err));
    }
  };

  return (
    <div className="space-y-6">
      <PageHeader
        title="Settings & System"
        description="Manage bundled `telpora` CLI PATH installation, external `telporad` daemon & OS service, custom TOML decoders, and Desktop notifications."
      />

      {/* Bundled CLI PATH Installer + Daemon Control */}
      <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2 text-base">
              <TerminalWindowIcon className="size-4 text-brand-accent" />
              Bundled `telpora` CLI Installer
            </CardTitle>
            <CardDescription>
              Symlink the bundled CLI sidecar into your PATH so terminal commands share live state with Desktop.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <div className="flex items-center justify-between gap-2">
              <StatusBadge
                status={
                  cliStatus?.state === "installed"
                    ? "active"
                    : cliStatus?.state === "outdated"
                      ? "warning"
                      : "inactive"
                }
                label={cliStatus?.state ?? "unknown"}
              />
              <div className="flex items-center gap-2">
                {cliStatus?.state === "installed" && (
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() =>
                      void ipc
                        .uninstallCliFromPath()
                        .then(() => {
                          toast.success("Removed CLI symlink");
                          onRefreshSystem();
                        })
                        .catch((e) => toast.error(String(e)))
                    }
                  >
                    Uninstall
                  </Button>
                )}
                <Button
                  size="sm"
                  onClick={() =>
                    void ipc
                      .installCliToPath()
                      .then(() => {
                        toast.success("Installed `telpora` CLI into PATH");
                        onRefreshSystem();
                      })
                      .catch((e) => toast.error(String(e)))
                  }
                >
                  {cliStatus?.state === "installed" ? "Reinstall CLI" : "Install CLI in PATH"}
                </Button>
              </div>
            </div>
            {cliStatus?.state === "installed" && (
              <p className="font-mono text-xs text-muted-foreground">
                {cliStatus.link_path} → {cliStatus.target_path}
              </p>
            )}
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2 text-base">
              <PowerIcon className="size-4 text-brand-accent" />
              Background Daemon (`telporad`)
            </CardTitle>
            <CardDescription>
              Always-external daemon shared by CLI, Desktop, Menu Bar Tray, and Local MCP.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <StatusBadge
                status={health?.ok ? "active" : "error"}
                label={
                  health?.ok
                    ? `Running (PID ${health.pid}, v${health.version})`
                    : "Stopped"
                }
              />
              <div className="flex items-center gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() =>
                    void ipc
                      .restartDaemon()
                      .then(() => {
                        toast.success("Restarted telporad");
                        onRefreshSystem();
                        return load();
                      })
                      .catch((e) => toast.error(String(e)))
                  }
                >
                  <ArrowClockwiseIcon className="size-3.5" />
                  Restart
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() =>
                    void (svcStatus?.installed
                      ? ipc.uninstallDaemonService()
                      : ipc.installDaemonService()
                    )
                      .then((next) => {
                        setSvcStatus(next);
                        toast.success(
                          next.installed
                            ? `Installed OS service (${next.platform})`
                            : "Removed OS service",
                        );
                      })
                      .catch((e) => toast.error(String(e)))
                  }
                >
                  {svcStatus?.installed ? "Uninstall OS Service" : "Install OS Service"}
                </Button>
              </div>
            </div>
            {svcStatus && (
              <p className="truncate font-mono text-xs text-muted-foreground">
                {svcStatus.platform}: {svcStatus.unit_path}
              </p>
            )}
          </CardContent>
        </Card>
      </div>

      {/* Notifications, Autostart & Updates */}
      <Card>
        <CardHeader>
          <CardTitle className="text-base">Desktop Preferences &amp; Updates</CardTitle>
        </CardHeader>
        <CardContent className="space-y-4">
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <SwitchInput
              label="Launch Telpora Desktop at login"
              checked={autostart}
              onChange={(v) =>
                void ipc
                  .setAutostartEnabled(v)
                  .then((next) => {
                    setAutostart(next);
                    toast.success(next ? "Autostart enabled" : "Autostart disabled");
                  })
                  .catch((e) => toast.error(String(e)))
              }
            />
            <SwitchInput
              label="Smart OS notifications"
              hint="Suppressed automatically when Desktop is focused."
              checked={localPrefs.notifications_enabled}
              onChange={(v) => void savePrefs({ ...localPrefs, notifications_enabled: v })}
            />
            <SwitchInput
              label="Notify on HTTP 5xx responses"
              checked={localPrefs.notify_5xx}
              onChange={(v) => void savePrefs({ ...localPrefs, notify_5xx: v })}
            />
            <SwitchInput
              label="Notify when Breakpoints pause traffic"
              checked={localPrefs.notify_breakpoints}
              onChange={(v) => void savePrefs({ ...localPrefs, notify_breakpoints: v })}
            />
          </div>

          <div className="flex flex-wrap items-end justify-between gap-3 border-t border-border pt-4">
            <div className="w-72">
              <TextInput
                label="Global Tray Shortcut"
                value={localPrefs.global_shortcut}
                onChange={(v) => setLocalPrefs({ ...localPrefs, global_shortcut: v })}
              />
            </div>
            <div className="flex items-center gap-2">
              <Button
                size="sm"
                variant="outline"
                onClick={() => void savePrefs(localPrefs).then(() => toast.success("Preferences saved"))}
              >
                <CheckCircleIcon className="size-4" />
                Save Shortcut
              </Button>
              <Button
                size="sm"
                variant="outline"
                onClick={() =>
                  void ipc
                    .checkCliUpdate()
                    .then((res) => {
                      setUpdateCheck(res);
                      toast.info(
                        res.update_available
                          ? `Update available: v${res.latest_version}`
                          : `Up to date (v${res.current_version})`,
                      );
                    })
                    .catch((e) => toast.error(String(e)))
                }
              >
                <CloudArrowDownIcon className="size-4" />
                Check for Updates
              </Button>
            </div>
          </div>
          {updateCheck && (
            <p className="font-mono text-xs text-muted-foreground">
              Current: v{updateCheck.current_version} · Latest: v{updateCheck.latest_version}
            </p>
          )}
        </CardContent>
      </Card>

      {/* Custom TOML Webhook/AI Decoders */}
      <Card>
        <CardHeader className="flex flex-row items-center justify-between gap-4">
          <div>
            <CardTitle className="text-base">
              Webhook &amp; AI Protocol Decoders ({decoders.length})
            </CardTitle>
            <CardDescription>
              16 built-in providers (11 webhooks + 5 AI/Agent) plus custom hot-reloaded TOML decoders.
            </CardDescription>
          </div>
          <Button
            size="sm"
            variant="outline"
            onClick={() =>
              void ipc.reloadDecoders().then(() => {
                toast.success("Hot-reloaded decoders in telporad");
                return load();
              })
            }
          >
            Reload Decoders
          </Button>
        </CardHeader>
        <CardContent className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <div className="space-y-3">
            <TextInput
              label="Custom Decoder Name"
              value={decoderName}
              onChange={setDecoderName}
              placeholder="acme"
            />
            <CodeInput
              label="Decoder TOML"
              value={decoderToml}
              onChange={setDecoderToml}
              language="toml"
              rows={9}
            />
            <Button
              size="sm"
              onClick={() =>
                void ipc
                  .saveCustomDecoder({ name: decoderName.trim(), raw_toml: decoderToml })
                  .then((next) => {
                    setDecoders(next);
                    toast.success(`Saved & reloaded decoder '${decoderName}'`);
                  })
                  .catch((e) => toast.error(String(e)))
              }
            >
              Save &amp; Hot-Reload Decoder
            </Button>
          </div>

          <div className="max-h-72 divide-y divide-border overflow-y-auto rounded-xl border border-border">
            {decoders.map((d) => (
              <div key={d.name} className="flex items-center justify-between gap-2 px-3.5 py-2 text-xs">
                <div className="flex items-center gap-2">
                  <span className="font-mono font-medium">{d.name}</span>
                  <Badge variant="outline" className="text-[10px]">
                    {d.category}
                  </Badge>
                  <Badge variant="secondary" className="text-[10px]">
                    {d.builtin ? "builtin" : "custom"}
                  </Badge>
                </div>
                {!d.builtin && (
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    onClick={() =>
                      void ipc
                        .deleteCustomDecoder(d.name)
                        .then(() => {
                          toast.success(`Deleted custom decoder '${d.name}'`);
                          return load();
                        })
                        .catch((e) => toast.error(String(e)))
                    }
                  >
                    <TrashIcon className="size-3.5 text-destructive" />
                  </Button>
                )}
              </div>
            ))}
          </div>
        </CardContent>
      </Card>

      {/* Live Daemon Logs */}
      <Card>
        <CardHeader className="flex flex-row items-center justify-between">
          <CardTitle className="text-base">Rotating Daemon Logs (`telporad.log`)</CardTitle>
          <Button size="sm" variant="outline" onClick={() => void load()}>
            Refresh Logs
          </Button>
        </CardHeader>
        <CardContent>
          <CodeBlock code={logs || "(No daemon log entries yet)"} />
        </CardContent>
      </Card>
    </div>
  );
}
