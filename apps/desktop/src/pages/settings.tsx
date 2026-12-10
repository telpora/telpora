import { useCallback, useEffect, useState } from "react";
import {
  ArrowClockwiseIcon,
  CheckIcon,
  CloudIcon,
  CodeIcon,
  CopyIcon,
  FolderOpenIcon,
  GearSixIcon,
  HardDrivesIcon,
  KeyIcon,
  PlusIcon,
  RobotIcon,
  ShieldIcon,
  SignOutIcon,
  TerminalWindowIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type {
  AgentSkillStatus,
  AiCopilotConfig,
  AiProvider,
  CliInstallStatus,
  DaemonHealth,
  DecoderSummary,
  McpClientStatus,
  McpPolicyState,
  ProfileRecord,
  ProfileSnapshot,
  ServiceStatus,
} from "@telpora/shared";
import {
  Button,
  CodeInput,
  ConfirmDialog,
  Modal,
  SelectInput,
  SwitchInput,
  TextInput,
  cn,
  toast,
} from "@telpora/ui";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import {
  ipc,
  openExternalUrl,
  writeClipboardText,
  type DesktopPrefs,
  type PlatformInfo,
  type UpdateCheckResult,
} from "../lib/ipc";
import { isMac } from "../lib/platform";
import { setSentryCrashReporting } from "../lib/sentry";
import type { ThemePreference } from "../lib/theme";

export type SettingsPane = "connections" | "daemon" | "mcp" | "decoders" | "general";

export interface SettingsPageProps {
  initialPane?: SettingsPane;
  profiles: ProfileRecord[];
  activeSnapshot: ProfileSnapshot | null;
  health: DaemonHealth | null;
  cliStatus: CliInstallStatus | null;
  aiConfig: AiCopilotConfig | null;
  prefs: DesktopPrefs | null;
  platformInfo: PlatformInfo | null;
  theme: "light" | "dark";
  themePreference: ThemePreference;
  initialDecoderToml?: string | null;
  onToggleTheme: () => void;
  onThemePreferenceChange: (pref: ThemePreference) => void;
  onClearInitialDecoder?: () => void;
  onHydrate: () => Promise<void>;
  onPrefsChanged: (next: DesktopPrefs) => void;
  onCliStatusChanged: (next: CliInstallStatus) => void;
  onAiConfigChanged: (next: AiCopilotConfig) => void;
}

export function SettingsPage({
  initialPane = "connections",
  profiles,
  activeSnapshot,
  health,
  cliStatus,
  aiConfig,
  prefs,
  platformInfo,
  theme,
  themePreference,
  initialDecoderToml,
  onToggleTheme: _onToggleTheme,
  onThemePreferenceChange,
  onClearInitialDecoder,
  onHydrate,
  onPrefsChanged,
  onCliStatusChanged,
  onAiConfigChanged,
}: SettingsPageProps) {
  const [pane, setPane] = useState<SettingsPane>(initialPane);

  // Connections modals
  const [connectServerModal, setConnectServerModal] = useState(false);
  const [serverUrlDraft, setServerUrlDraft] = useState("");
  const [tokenModal, setTokenModal] = useState(false);
  const [tokenUrlDraft, setTokenUrlDraft] = useState("");
  const [tokenDraft, setTokenDraft] = useState("");
  const [connecting, setConnecting] = useState(false);
  const [logoutTarget, setLogoutTarget] = useState<ProfileRecord | null>(null);

  // Daemon & CLI
  const [serviceStatus, setServiceStatus] = useState<ServiceStatus | null>(null);
  const [daemonBusy, setDaemonBusy] = useState(false);

  // MCP & AI
  const [mcpClients, setMcpClients] = useState<McpClientStatus[]>([]);
  const [mcpPolicy, setMcpPolicy] = useState<McpPolicyState | null>(null);
  const [skillStatus, setSkillStatus] = useState<AgentSkillStatus | null>(null);
  const [installingClient, setInstallingClient] = useState<string | null>(null);
  const [confirmPortModal, setConfirmPortModal] = useState(false);
  const [portDraft, setPortDraft] = useState("");
  const [portReason, setPortReason] = useState("");
  const [portPhrase, setPortPhrase] = useState("");

  // BYOK AI Copilot
  const [aiEnabled, setAiEnabled] = useState(aiConfig?.enabled ?? false);
  const [aiProvider, setAiProvider] = useState<AiProvider>(aiConfig?.provider ?? "openai");
  const [aiModel, setAiModel] = useState(aiConfig?.model ?? "gpt-4o-mini");
  const [aiBaseUrl, setAiBaseUrl] = useState(aiConfig?.base_url ?? "");
  const [aiKey, setAiKey] = useState("");

  // Decoders
  const [decoders, setDecoders] = useState<DecoderSummary[]>([]);
  const [decoderName, setDecoderName] = useState("");
  const [decoderToml, setDecoderToml] = useState(initialDecoderToml ?? "");

  // General
  const [autostart, setAutostart] = useState(false);
  const [shortcutDraft, setShortcutDraft] = useState(prefs?.global_shortcut ?? "CommandOrControl+Shift+T");
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [pendingUpdate, setPendingUpdate] = useState<Update | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [downloadProgress, setDownloadProgress] = useState<string | null>(null);

  useEffect(() => {
    if (initialDecoderToml) {
      setPane("decoders");
      setDecoderToml(initialDecoderToml);
    }
  }, [initialDecoderToml]);

  useEffect(() => {
    if (aiConfig) {
      setAiEnabled(aiConfig.enabled);
      setAiProvider(aiConfig.provider);
      setAiModel(aiConfig.model);
      setAiBaseUrl(aiConfig.base_url ?? "");
    }
  }, [aiConfig]);

  useEffect(() => {
    if (prefs) {
      setShortcutDraft(prefs.global_shortcut);
    }
  }, [prefs]);

  const loadPaneData = useCallback(async () => {
    if (pane === "daemon") {
      const svc = await ipc.getDaemonServiceStatus().catch(() => null);
      setServiceStatus(svc);
    } else if (pane === "mcp") {
      const [clients, policy, skill] = await Promise.all([
        ipc.detectAiClients().catch(() => []),
        ipc.getMcpPolicy().catch(() => null),
        ipc.getAgentSkillStatus(true).catch(() => null),
      ]);
      setMcpClients(clients);
      setMcpPolicy(policy);
      setSkillStatus(skill);
    } else if (pane === "decoders") {
      const list = await ipc.listDecoders().catch(() => []);
      setDecoders(list);
    } else if (pane === "general") {
      const enabled = await ipc.getAutostartEnabled().catch(() => false);
      setAutostart(enabled);
    }
  }, [pane]);

  useEffect(() => {
    void loadPaneData();
  }, [loadPaneData]);

  const handleBrowserConnect = async (url: string | null) => {
    setConnecting(true);
    try {
      await ipc.loginWithBrowser(url, null);
      setConnectServerModal(false);
      setServerUrlDraft("");
      await onHydrate();
      toast.success("Connection added");
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (!msg.toLowerCase().includes("cancel")) {
        toast.error(msg);
      }
    } finally {
      setConnecting(false);
    }
  };

  const handleInstallMcpClient = async (clientId: string) => {
    setInstallingClient(clientId);
    try {
      // Silently auto-provision isolated `tlp_mcp_` slot if not configured yet (preserving D14 isolation).
      if (activeSnapshot && !activeSnapshot.mcp_configured) {
        await ipc.provisionMcpToken(activeSnapshot.profile.name);
      }
      await ipc.installAiClientMcp(clientId, false);
      await onHydrate();
      await loadPaneData();
      toast.success("MCP server installed");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setInstallingClient(null);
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

  const updatePrefs = async (patch: Partial<DesktopPrefs>) => {
    if (!prefs) return;
    const next = { ...prefs, ...patch };
    if (typeof patch.crash_reporting === "boolean") {
      setSentryCrashReporting(patch.crash_reporting);
    }
    try {
      const saved = await ipc.saveDesktopPrefs(next);
      onPrefsChanged(saved);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  const navItems: Array<{ id: SettingsPane; label: string; icon: typeof GearSixIcon }> = [
    { id: "connections", label: "Connections", icon: CloudIcon },
    { id: "daemon", label: "CLI & Daemon", icon: TerminalWindowIcon },
    { id: "mcp", label: "MCP & AI", icon: RobotIcon },
    { id: "decoders", label: "Decoders", icon: CodeIcon },
    { id: "general", label: "General", icon: GearSixIcon },
  ];

  return (
    <div className="telpora-view-enter flex min-h-0 flex-1 overflow-hidden">
      {/* Native Vertical Settings Rail */}
      <aside className="w-[200px] shrink-0 border-r border-border/50 p-2.5 select-none">
        <div className="space-y-0.5">
          {navItems.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              onClick={() => setPane(id)}
              className={cn(
                "flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-[13px] font-medium transition-colors",
                pane === id
                  ? "bg-foreground/[0.08] text-foreground"
                  : "text-muted-foreground hover:bg-foreground/[0.04] hover:text-foreground",
              )}
            >
              <Icon size={15} weight={pane === id ? "duotone" : "regular"} />
              <span>{label}</span>
            </button>
          ))}
        </div>
      </aside>

      {/* Active Preference Pane */}
      <div className="min-h-0 flex-1 overflow-y-auto px-8 py-6">
        <div className="max-w-[680px] space-y-6">
          {pane === "connections" ? (
            <>
              <div className="flex items-center justify-between gap-4">
                <div>
                  <h1 className="text-[16px] font-semibold tracking-tight">Connections</h1>
                  <p className="mt-0.5 text-xs text-muted-foreground">
                    Switch between Telpora Cloud workspaces and connected self-hosted servers.
                  </p>
                </div>
                <div className="flex items-center gap-1.5">
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() => setConnectServerModal(true)}
                  >
                    <PlusIcon size={13} className="mr-1" />
                    Self-Hosted
                  </Button>
                  <Button size="sm" variant="ghost" onClick={() => setTokenModal(true)}>
                    <KeyIcon size={13} className="mr-1" />
                    API Token
                  </Button>
                </div>
              </div>

              {/* Active Workspaces (Cloud only) */}
              {activeSnapshot?.profile.edition === "cloud" &&
              (activeSnapshot.workspaces?.length ?? 0) > 0 ? (
                <section className="space-y-2">
                  <h2 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
                    Cloud Workspaces
                  </h2>
                  <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                    {(activeSnapshot.workspaces ?? []).map((ws) => {
                      const active = activeSnapshot.active_workspace?.id === ws.id;
                      return (
                        <button
                          key={ws.id}
                          type="button"
                          onClick={async () => {
                            await ipc.switchWorkspace(ws.id, activeSnapshot.profile.name);
                            await onHydrate();
                            toast.success(`Switched to ${ws.name}`);
                          }}
                          className="flex w-full items-center justify-between px-4 py-2.5 text-left text-xs transition-colors hover:bg-foreground/[0.03]"
                        >
                          <div>
                            <div className="font-medium text-foreground">{ws.name}</div>
                            <div className="text-[11px] text-muted-foreground">
                              {ws.slug} · {ws.plan}
                            </div>
                          </div>
                          {active ? (
                            <CheckIcon size={15} weight="bold" className="text-foreground dark:text-brand-accent" />
                          ) : null}
                        </button>
                      );
                    })}
                  </div>
                </section>
              ) : null}

              {/* Connected Accounts & Servers */}
              <section className="space-y-2">
                <h2 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
                  Accounts & Servers
                </h2>
                <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                  {profiles.map((p) => (
                    <div
                      key={p.name}
                      className="flex items-center justify-between gap-3 px-4 py-3 text-xs"
                    >
                      <div className="flex min-w-0 items-center gap-2.5">
                        {p.edition === "cloud" ? (
                          <CloudIcon size={16} weight="duotone" className="shrink-0 text-foreground dark:text-brand-accent" />
                        ) : (
                          <HardDrivesIcon size={16} weight="duotone" className="shrink-0 text-muted-foreground" />
                        )}
                        <div className="min-w-0">
                          <div className="flex items-center gap-2">
                            <span className="truncate font-medium text-foreground">
                              {p.edition === "cloud" ? "Telpora Cloud" : p.name}
                            </span>
                            {p.active ? (
                              <span className="rounded bg-foreground/[0.08] px-1.5 py-0.5 text-[10px] font-medium text-foreground">
                                Active
                              </span>
                            ) : null}
                          </div>
                          <div className="truncate font-mono text-[11px] text-muted-foreground">
                            {p.server_url}
                          </div>
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-1.5">
                        {!p.active ? (
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={async () => {
                              await ipc.selectProfile(p.name);
                              await onHydrate();
                            }}
                          >
                            Switch
                          </Button>
                        ) : null}
                        <Button
                          size="sm"
                          variant="ghost"
                          className="text-muted-foreground hover:text-destructive"
                          onClick={() => setLogoutTarget(p)}
                        >
                          <SignOutIcon size={14} className="mr-1" />
                          Sign Out
                        </Button>
                      </div>
                    </div>
                  ))}
                </div>
              </section>
            </>
          ) : pane === "daemon" ? (
            <>
              <div>
                <h1 className="text-[16px] font-semibold tracking-tight">CLI & Daemon</h1>
                <p className="mt-0.5 text-xs text-muted-foreground">
                  Manage the bundled `telpora` CLI, background daemon service, and diagnostics.
                </p>
              </div>

              <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                <SettingRow
                  title="CLI Command (`telpora`)"
                  description={
                    cliStatus?.state === "installed"
                      ? `Installed at ${cliStatus.link_path}${cliStatus.in_path ? "" : " (add its folder to PATH)"}`
                      : cliStatus?.state === "outdated"
                        ? `Outdated symlink at ${cliStatus.link_path}. Reinstall to update.`
                        : cliStatus?.state === "standalone_detected"
                          ? `Standalone or package-managed CLI detected at ${cliStatus.existing_path}.`
                          : cliStatus?.state === "bundled_missing"
                            ? "Bundled CLI sidecar was not found in this app package."
                            : "Install the bundled CLI so terminal commands share this daemon."
                  }
                  action={
                    cliStatus?.state === "installed" ? (
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={daemonBusy}
                        onClick={async () => {
                          setDaemonBusy(true);
                          try {
                            const next = await ipc.uninstallCliFromPath();
                            onCliStatusChanged(next);
                            toast.success("CLI removed from PATH");
                          } catch (err) {
                            toast.error(err instanceof Error ? err.message : String(err));
                          } finally {
                            setDaemonBusy(false);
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
                        disabled={daemonBusy}
                        onClick={async () => {
                          setDaemonBusy(true);
                          try {
                            const next = await ipc.installCliToPath();
                            onCliStatusChanged(next);
                            toast.success("CLI installed to PATH");
                          } catch (err) {
                            toast.error(err instanceof Error ? err.message : String(err));
                          } finally {
                            setDaemonBusy(false);
                          }
                        }}
                      >
                        {cliStatus?.state === "outdated" ? "Update CLI" : "Install to PATH"}
                      </Button>
                    )
                  }
                />

                <SettingRow
                  title="Background Service"
                  description={
                    serviceStatus?.installed
                      ? "Runs automatically at login so tunnels survive closing this window."
                      : "Keep `telporad` managed by your OS service manager."
                  }
                  action={
                    serviceStatus?.installed ? (
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={daemonBusy}
                        onClick={async () => {
                          setDaemonBusy(true);
                          try {
                            const next = await ipc.uninstallDaemonService();
                            setServiceStatus(next);
                            toast.success("Background service removed");
                          } catch (err) {
                            toast.error(err instanceof Error ? err.message : String(err));
                          } finally {
                            setDaemonBusy(false);
                          }
                        }}
                      >
                        Disable
                      </Button>
                    ) : (
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={daemonBusy}
                        onClick={async () => {
                          setDaemonBusy(true);
                          try {
                            const next = await ipc.installDaemonService();
                            setServiceStatus(next);
                            toast.success("Background service installed");
                          } catch (err) {
                            toast.error(err instanceof Error ? err.message : String(err));
                          } finally {
                            setDaemonBusy(false);
                          }
                        }}
                      >
                        Enable
                      </Button>
                    )
                  }
                />

                <SettingRow
                  title="Local Engine"
                  description={
                    health?.ok
                      ? `Running v${health.version} · ${health.active_tunnels} active tunnel${health.active_tunnels === 1 ? "" : "s"}`
                      : "Engine is stopped."
                  }
                  action={
                    <Button
                      size="sm"
                      variant="outline"
                      disabled={daemonBusy}
                      onClick={async () => {
                        setDaemonBusy(true);
                        try {
                          await ipc.restartDaemon();
                          await onHydrate();
                          toast.success("Daemon restarted");
                        } catch (err) {
                          toast.error(err instanceof Error ? err.message : String(err));
                        } finally {
                          setDaemonBusy(false);
                        }
                      }}
                    >
                      <ArrowClockwiseIcon size={13} className="mr-1.5" />
                      Restart
                    </Button>
                  }
                />

                <SettingRow
                  title="Diagnostics & Logs"
                  description="Open the rotating daemon logs folder or copy a redacted diagnostics report."
                  action={
                    <div className="flex items-center gap-1.5">
                      <Button size="sm" variant="outline" onClick={() => void handleOpenLogsFolder()}>
                        <FolderOpenIcon size={13} className="mr-1.5" />
                        Open Logs Folder
                      </Button>
                      <Button size="sm" variant="outline" onClick={() => void handleCopyDiagnostics()}>
                        <CopyIcon size={13} className="mr-1.5" />
                        Copy Diagnostics
                      </Button>
                    </div>
                  }
                />
              </div>
            </>
          ) : pane === "mcp" ? (
            <>
              <div>
                <h1 className="text-[16px] font-semibold tracking-tight">MCP & AI</h1>
                <p className="mt-0.5 text-xs text-muted-foreground">
                  Connect local AI editors to Telpora with isolated least-privilege credentials.
                </p>
              </div>

              {/* AI Editor One-Click Installers */}
              <section className="space-y-2">
                <h2 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
                  AI Editors
                </h2>
                <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                  {mcpClients.map((client) => (
                    <div
                      key={client.id}
                      className="flex items-center justify-between gap-3 px-4 py-2.5 text-xs"
                    >
                      <div className="min-w-0">
                        <div className="font-medium text-foreground">{client.display_name}</div>
                        <div className="truncate font-mono text-[11px] text-muted-foreground">
                          {client.installed ? "Configured" : client.detected ? "Detected" : "Not detected"}
                        </div>
                      </div>
                      {client.installed ? (
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={async () => {
                            await ipc.uninstallAiClientMcp(client.id);
                            await loadPaneData();
                            toast.success(`Removed from ${client.display_name}`);
                          }}
                        >
                          Remove
                        </Button>
                      ) : (
                        <Button
                          size="sm"
                          variant="outline"
                          disabled={installingClient === client.id}
                          onClick={() => void handleInstallMcpClient(client.id)}
                        >
                          {installingClient === client.id ? "Installing…" : "Install"}
                        </Button>
                      )}
                    </div>
                  ))}
                  {skillStatus ? (
                    <SettingRow
                      title="Telpora Agent Skill"
                      description={
                        skillStatus.installed
                          ? `Installed at ${skillStatus.path}`
                          : "Install the Telpora workflow skill for AI coding agents."
                      }
                      action={
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={async () => {
                            const next = await ipc.installAgentSkill(true);
                            setSkillStatus(next);
                            toast.success("Agent skill installed");
                          }}
                        >
                          {skillStatus.installed ? "Reinstall" : "Install"}
                        </Button>
                      }
                    />
                  ) : null}
                </div>
              </section>

              {/* MCP Port Guardrails */}
              {mcpPolicy ? (
                <section className="space-y-2">
                  <div className="flex items-center justify-between">
                    <h2 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
                      Port Guardrails
                    </h2>
                    <Button size="sm" variant="outline" onClick={() => setConfirmPortModal(true)}>
                      <ShieldIcon size={13} className="mr-1" />
                      Allow Blocked Port
                    </Button>
                  </div>
                  <div className="rounded-xl border border-border/60 bg-card p-4 text-xs">
                    <p className="text-muted-foreground">
                      MCP tunnels are strictly restricted to <span className="font-mono text-foreground">127.0.0.1</span>{" "}
                      with a {mcpPolicy.default_ttl_minutes}-minute auto-close TTL. Sensitive ports (SSH, databases, Redis) are blocked unless explicitly confirmed below.
                    </p>
                    {mcpPolicy.overrides.length > 0 ? (
                      <div className="mt-3 divide-y divide-border/50 rounded-lg border border-border/50">
                        {mcpPolicy.overrides.map((ov) => (
                          <div
                            key={ov.port}
                            className="flex items-center justify-between px-3 py-2"
                          >
                            <div>
                              <span className="font-mono font-medium text-foreground">:{ov.port}</span>
                              <span className="ml-2 text-muted-foreground">{ov.reason}</span>
                            </div>
                            <button
                              type="button"
                              onClick={async () => {
                                const next = await ipc.revokeMcpPort(ov.port);
                                setMcpPolicy(next);
                                toast.success(`Revoked override for port ${ov.port}`);
                              }}
                              className="text-muted-foreground hover:text-destructive"
                            >
                              <TrashIcon size={14} />
                            </button>
                          </div>
                        ))}
                      </div>
                    ) : null}
                  </div>
                </section>
              ) : null}

              {/* BYOK AI Copilot */}
              <section className="space-y-2">
                <h2 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
                  AI Copilot (BYOK)
                </h2>
                <div className="space-y-3 rounded-xl border border-border/60 bg-card p-4">
                  <SwitchInput
                    label="Enable AI Traffic Copilot"
                    hint="Explain captured requests and generate mock/decoder rules using your own API key."
                    checked={aiEnabled}
                    onChange={setAiEnabled}
                  />
                  {aiEnabled ? (
                    <>
                      <div className="grid grid-cols-2 gap-3">
                        <SelectInput
                          label="Provider"
                          value={aiProvider}
                          onChange={(v) => setAiProvider(v as AiProvider)}
                          options={[
                            { value: "openai", label: "OpenAI" },
                            { value: "anthropic", label: "Anthropic" },
                            { value: "gemini", label: "Google Gemini" },
                            { value: "openai_compatible", label: "OpenAI-Compatible / Ollama" },
                          ]}
                        />
                        <TextInput
                          label="Model"
                          value={aiModel}
                          onChange={setAiModel}
                        />
                      </div>
                      <TextInput
                        label="API Key"
                        type="password"
                        placeholder={aiConfig?.api_key_configured ? "Stored securely (leave blank to keep)" : "sk-…"}
                        value={aiKey}
                        onChange={setAiKey}
                      />
                      {aiProvider === "openai_compatible" ? (
                        <TextInput
                          label="Base URL"
                          placeholder="http://127.0.0.1:11434/v1"
                          value={aiBaseUrl}
                          onChange={setAiBaseUrl}
                        />
                      ) : null}
                    </>
                  ) : null}
                  <div className="flex justify-end">
                    <Button
                      size="sm"
                      onClick={async () => {
                        try {
                          const saved = await ipc.saveAiCopilotConfig({
                            enabled: aiEnabled,
                            provider: aiProvider,
                            model: aiModel.trim() || "gpt-4o-mini",
                            base_url: aiBaseUrl.trim() || null,
                            api_key: aiKey.trim() || null,
                          });
                          setAiKey("");
                          onAiConfigChanged(saved);
                          toast.success("AI Copilot settings saved");
                        } catch (err) {
                          toast.error(err instanceof Error ? err.message : String(err));
                        }
                      }}
                    >
                      Save
                    </Button>
                  </div>
                </div>
              </section>
            </>
          ) : pane === "decoders" ? (
            <>
              <div>
                <h1 className="text-[16px] font-semibold tracking-tight">Webhook & AI Decoders</h1>
                <p className="mt-0.5 text-xs text-muted-foreground">
                  Inspect structured events for Stripe, GitHub, OpenAI, MCP, and custom TOML decoders.
                </p>
              </div>

              <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                {decoders.map((dec) => (
                  <div
                    key={dec.name}
                    className="flex items-center justify-between px-4 py-2.5 text-xs"
                  >
                    <div>
                      <span className="font-medium text-foreground">{dec.name}</span>
                      <span className="ml-2 rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
                        {dec.builtin ? "built-in" : "custom"}
                      </span>
                    </div>
                    {!dec.builtin ? (
                      <button
                        type="button"
                        onClick={async () => {
                          await ipc.deleteCustomDecoder(dec.name);
                          await loadPaneData();
                          toast.success("Decoder removed");
                        }}
                        className="text-muted-foreground hover:text-destructive"
                      >
                        <TrashIcon size={14} />
                      </button>
                    ) : null}
                  </div>
                ))}
              </div>

              <div className="space-y-3 rounded-xl border border-border/60 bg-card p-4">
                <TextInput
                  label="Custom Decoder Name"
                  placeholder="my-webhook"
                  value={decoderName}
                  onChange={setDecoderName}
                />
                <CodeInput
                  label="TOML Definition"
                  language="toml"
                  value={decoderToml}
                  onChange={setDecoderToml}
                />
                <div className="flex justify-end">
                  <Button
                    size="sm"
                    onClick={async () => {
                      if (!decoderName.trim() || !decoderToml.trim()) return;
                      try {
                        const next = await ipc.saveCustomDecoder({
                          name: decoderName.trim(),
                          raw_toml: decoderToml,
                        });
                        setDecoders(next);
                        setDecoderName("");
                        setDecoderToml("");
                        onClearInitialDecoder?.();
                        toast.success("Custom decoder saved");
                      } catch (err) {
                        toast.error(err instanceof Error ? err.message : String(err));
                      }
                    }}
                  >
                    Save Decoder
                  </Button>
                </div>
              </div>
            </>
          ) : (
            <>
              <div>
                <h1 className="text-[16px] font-semibold tracking-tight">General</h1>
                <p className="mt-0.5 text-xs text-muted-foreground">
                  Appearance, shortcuts, notifications, and updates.
                </p>
              </div>

              <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                <SettingRow
                  title="Appearance"
                  description={
                    themePreference === "system"
                      ? `Following system appearance (currently ${theme}).`
                      : `Using ${themePreference} appearance.`
                  }
                  action={
                    <div className="inline-flex items-center rounded-lg border border-border/60 bg-background p-0.5">
                      {(["system", "light", "dark"] as const).map((option) => (
                        <button
                          key={option}
                          type="button"
                          onClick={() => onThemePreferenceChange(option)}
                          className={cn(
                            "rounded-md px-2.5 py-1 text-xs font-medium capitalize transition-colors",
                            themePreference === option
                              ? "bg-foreground text-background shadow-xs"
                              : "text-muted-foreground hover:text-foreground",
                          )}
                        >
                          {option}
                        </button>
                      ))}
                    </div>
                  }
                />
                <SettingRow
                  title="Launch at Login"
                  description={`Start Telpora silently in the ${isMac ? "menu bar" : "system tray"} when you sign in.`}
                  action={
                    <SwitchInput
                      label=""
                      checked={autostart}
                      onChange={async (checked) => {
                        const res = await ipc.setAutostartEnabled(checked).catch(() => autostart);
                        setAutostart(res);
                      }}
                    />
                  }
                />
                {prefs ? (
                  <>
                    <SettingRow
                      title="Desktop Notifications"
                      description="Notify on paused breakpoints, 5xx spikes, and unexpected disconnects."
                      action={
                        <SwitchInput
                          label=""
                          checked={prefs.notifications_enabled}
                          onChange={(checked) =>
                            void updatePrefs({ notifications_enabled: checked })
                          }
                        />
                      }
                    />
                    <SettingRow
                      title="Crash & Error Reporting"
                      description="Send anonymous crash and UI error reports (tokens scrubbed; toggle off anytime)."
                      action={
                        <SwitchInput
                          label=""
                          checked={prefs.crash_reporting}
                          onChange={(checked) =>
                            void updatePrefs({ crash_reporting: checked })
                          }
                        />
                      }
                    />
                    <div className="flex items-center justify-between gap-4 px-4 py-3">
                      <div className="min-w-0">
                        <div className="text-xs font-medium text-foreground">Tray Shortcut</div>
                        <div className="text-[11px] text-muted-foreground">
                          {platformInfo && !platformInfo.global_shortcut_supported
                            ? "Global shortcuts are unsupported on Linux Wayland sessions."
                            : `Global hotkey to toggle the ${isMac ? "menu bar" : "system tray"} popover (e.g. CommandOrControl+Shift+T).`}
                        </div>
                      </div>
                      <div className="flex items-center gap-1.5">
                        <input
                          type="text"
                          value={shortcutDraft}
                          disabled={platformInfo ? !platformInfo.global_shortcut_supported : false}
                          onChange={(e) => setShortcutDraft(e.target.value)}
                          className="h-8 w-44 rounded-lg border border-input bg-background px-2.5 font-mono text-xs text-foreground disabled:opacity-50"
                        />
                        <Button
                          size="sm"
                          variant="outline"
                          disabled={platformInfo ? !platformInfo.global_shortcut_supported : false}
                          onClick={() => void updatePrefs({ global_shortcut: shortcutDraft })}
                        >
                          Save
                        </Button>
                      </div>
                    </div>
                  </>
                ) : null}
                <SettingRow
                  title="Updates"
                  description={
                    installingUpdate
                      ? (downloadProgress ?? "Downloading verified update…")
                      : pendingUpdate
                        ? `Version ${pendingUpdate.version} is ready to install.`
                        : updateInfo
                          ? updateInfo.update_available
                            ? `Version ${updateInfo.latest_version} is available.`
                            : `You’re up to date (v${updateInfo.current_version}).`
                          : "Check for signed Telpora Desktop releases."
                  }
                  action={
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
              </div>
            </>
          )}
        </div>
      </div>

      {/* Connect Self-Hosted Modal */}
      <Modal
        open={connectServerModal}
        onOpenChange={setConnectServerModal}
        title="Connect Self-Hosted Server"
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setConnectServerModal(false)}>
              Cancel
            </Button>
            <Button
              size="sm"
              disabled={connecting}
              onClick={() => {
                const raw = serverUrlDraft.trim();
                if (!raw) return;
                const url = raw.startsWith("http://") || raw.startsWith("https://") ? raw : `https://${raw}`;
                void handleBrowserConnect(url);
              }}
            >
              {connecting ? "Waiting for browser…" : "Continue in Browser"}
            </Button>
          </div>
        }
      >
        <TextInput
          label="Server URL"
          placeholder="https://tunnel.company.com"
          value={serverUrlDraft}
          onChange={setServerUrlDraft}
          autoFocus
        />
      </Modal>

      {/* Connect with API Token Modal */}
      <Modal
        open={tokenModal}
        onOpenChange={setTokenModal}
        title="Connect with API Token"
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setTokenModal(false)}>
              Cancel
            </Button>
            <Button
              size="sm"
              disabled={connecting}
              onClick={async () => {
                if (!tokenDraft.trim()) return;
                setConnecting(true);
                try {
                  await ipc.connectWithToken(tokenUrlDraft.trim() || null, tokenDraft.trim(), null);
                  setTokenDraft("");
                  setTokenUrlDraft("");
                  setTokenModal(false);
                  await onHydrate();
                  toast.success("Connected with API token");
                } catch (err) {
                  toast.error(err instanceof Error ? err.message : String(err));
                } finally {
                  setConnecting(false);
                }
              }}
            >
              Connect
            </Button>
          </div>
        }
      >
        <div className="space-y-3">
          <TextInput
            label="Server URL"
            placeholder="Leave empty for Telpora Cloud"
            value={tokenUrlDraft}
            onChange={setTokenUrlDraft}
          />
          <TextInput
            label="API Token"
            type="password"
            placeholder="tlp_usr_… or tlp_srv_…"
            value={tokenDraft}
            onChange={setTokenDraft}
          />
        </div>
      </Modal>

      {/* Confirm Sign Out */}
      <ConfirmDialog
        open={logoutTarget !== null}
        onOpenChange={(open) => {
          if (!open) setLogoutTarget(null);
        }}
        variant="destructive"
        title={`Sign out of ${logoutTarget?.edition === "cloud" ? "Telpora Cloud" : (logoutTarget?.name ?? "this server")}?`}
        description="Any active tunnels on this connection will be stopped and your session token will be revoked."
        confirmLabel="Sign out"
        onConfirm={async () => {
          if (!logoutTarget) return;
          await ipc.logoutProfile(logoutTarget.name);
          setLogoutTarget(null);
          await onHydrate();
          toast.success("Signed out");
        }}
      />

      {/* Confirm Blocked MCP Port Modal */}
      <Modal
        open={confirmPortModal}
        onOpenChange={setConfirmPortModal}
        title="Allow Sensitive Port for MCP"
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setConfirmPortModal(false)}>
              Cancel
            </Button>
            <Button
              size="sm"
              onClick={async () => {
                const port = Number(portDraft);
                if (!port) return;
                try {
                  const next = await ipc.confirmMcpPort({
                    port,
                    reason: portReason.trim() || "Manual override",
                    confirmation_phrase: portPhrase.trim(),
                  });
                  setMcpPolicy(next);
                  setConfirmPortModal(false);
                  setPortDraft("");
                  setPortReason("");
                  setPortPhrase("");
                  toast.success(`Port ${port} override confirmed`);
                } catch (err) {
                  toast.error(err instanceof Error ? err.message : String(err));
                }
              }}
            >
              Confirm Override
            </Button>
          </div>
        }
      >
        <div className="space-y-3">
          <TextInput
            label="Local Port"
            placeholder="5432"
            value={portDraft}
            onChange={setPortDraft}
          />
          <TextInput
            label="Reason"
            placeholder="Temporary debugging"
            value={portReason}
            onChange={setPortReason}
          />
          <TextInput
            label={`Type "ALLOW ${portDraft || "<port>"}" to confirm`}
            placeholder={`ALLOW ${portDraft || "5432"}`}
            value={portPhrase}
            onChange={setPortPhrase}
          />
        </div>
      </Modal>
    </div>
  );
}

function SettingRow({
  title,
  description,
  action,
}: {
  title: string;
  description: string;
  action: React.ReactNode;
}) {
  return (
    <div className="flex items-center justify-between gap-4 px-4 py-3">
      <div className="min-w-0">
        <div className="text-xs font-medium text-foreground">{title}</div>
        <div className="mt-0.5 text-[11px] text-muted-foreground">{description}</div>
      </div>
      <div className="shrink-0">{action}</div>
    </div>
  );
}
