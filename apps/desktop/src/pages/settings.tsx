import { useCallback, useEffect, useState } from "react";
import {
  CheckIcon,
  CloudIcon,
  CodeIcon,
  GearSixIcon,
  HardDrivesIcon,
  KeyIcon,
  PlugsConnectedIcon,
  PlusIcon,
  SignOutIcon,
  SparkleIcon,
} from "@phosphor-icons/react";
import type {
  AgentSkillStatus,
  AiCopilotConfig,
  CliInstallStatus,
  DaemonHealth,
  DecoderSummary,
  McpClientStatus,
  McpPolicyState,
  ProfileRecord,
  ProfileSnapshot,
} from "@telpora/shared";
import {
  Badge,
  Button,
  ConfirmDialog,
  Modal,
  PageHeader,
  PasswordInput,
  PortInput,
  ResourceList,
  ResourceRow,
  SectionCard,
  SettingsLayout,
  TextInput,
  toast,
  type SettingsNavItem,
} from "@telpora/ui";
import { AssistantSettings } from "../components/settings/assistant-settings";
import { BrandLogo } from "../components/brand-logo";
import { DecodersSettings } from "../components/settings/decoders-settings";
import { GeneralSettings } from "../components/settings/general-settings";
import { McpSettings } from "../components/settings/mcp-settings";
import { ipc, type DesktopPrefs, type PlatformInfo } from "../lib/ipc";
import { setSentryCrashReporting } from "../lib/sentry";
import type { ThemePreference } from "../lib/theme";

export type SettingsPane = "general" | "connections" | "mcp" | "assistant" | "decoders";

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
  initialPane = "general",
  profiles,
  activeSnapshot,
  health,
  cliStatus,
  aiConfig,
  prefs,
  themePreference,
  initialDecoderToml,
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

  // MCP
  const [mcpClients, setMcpClients] = useState<McpClientStatus[]>([]);
  const [mcpPolicy, setMcpPolicy] = useState<McpPolicyState | null>(null);
  const [skillStatus, setSkillStatus] = useState<AgentSkillStatus | null>(null);
  const [installingClient, setInstallingClient] = useState<string | null>(null);
  const [confirmPortModal, setConfirmPortModal] = useState(false);
  const [portDraft, setPortDraft] = useState<number | "">("");
  const [portReason, setPortReason] = useState("");
  const [portPhrase, setPortPhrase] = useState("");

  // Decoders
  const [decoders, setDecoders] = useState<DecoderSummary[]>([]);

  // General
  const [autostart, setAutostart] = useState(false);

  useEffect(() => {
    setPane(initialPane);
  }, [initialPane]);

  useEffect(() => {
    if (initialDecoderToml) {
      setPane("decoders");
    }
  }, [initialDecoderToml]);

  const loadPaneData = useCallback(async () => {
    if (pane === "general") {
      const enabled = await ipc.getAutostartEnabled().catch(() => false);
      setAutostart(enabled);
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

  const handleUninstallMcpClient = async (clientId: string, displayName: string) => {
    try {
      await ipc.uninstallAiClientMcp(clientId);
      await loadPaneData();
      toast.success(`Removed from ${displayName}`);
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

  const navItems: SettingsNavItem[] = [
    {
      id: "general",
      label: "General",
      icon: <GearSixIcon weight={pane === "general" ? "duotone" : "regular"} />,
    },
    {
      id: "mcp",
      label: "MCP",
      icon: <BrandLogo name="mcp" className="size-4" />,
    },
    {
      id: "assistant",
      label: "Assistant",
      icon: <SparkleIcon weight={pane === "assistant" ? "duotone" : "regular"} />,
    },
    {
      id: "decoders",
      label: "Decoders",
      icon: <CodeIcon weight={pane === "decoders" ? "duotone" : "regular"} />,
    },
    {
      id: "connections",
      label: "Connections",
      icon: <CloudIcon weight={pane === "connections" ? "duotone" : "regular"} />,
    },
  ];

  return (
    <div className="space-y-6">
      <PageHeader
        title="Settings"
        description="Manage appearance, connections, MCP clients, AI assistant, and webhook decoders."
      />

      <SettingsLayout
        navTitle="Settings"
        items={navItems}
        activeId={pane}
        onSelect={(id) => setPane(id as SettingsPane)}
      >
        {pane === "general" ? (
          <GeneralSettings
            health={health}
            cliStatus={cliStatus}
            prefs={prefs}
            themePreference={themePreference}
            autostart={autostart}
            onAutostartChanged={setAutostart}
            onThemePreferenceChange={onThemePreferenceChange}
            onUpdatePrefs={updatePrefs}
            onCliStatusChanged={onCliStatusChanged}
            onHydrate={onHydrate}
          />
        ) : pane === "connections" ? (
          <div className="space-y-5">
            {activeSnapshot?.profile.edition === "cloud" &&
            (activeSnapshot.workspaces?.length ?? 0) > 0 ? (
              <SectionCard
                flush
                icon={<CloudIcon weight="duotone" />}
                title="Cloud Workspaces"
                description="Switch the active Telpora Cloud workspace for new tunnels and resources."
              >
                <ResourceList contained={false}>
                  {(activeSnapshot.workspaces ?? []).map((ws) => {
                    const active = activeSnapshot.active_workspace?.id === ws.id;
                    return (
                      <ResourceRow
                        key={ws.id}
                        active={active}
                        onClick={async () => {
                          await ipc.switchWorkspace(ws.id, activeSnapshot.profile.name);
                          await onHydrate();
                          toast.success(`Switched to ${ws.name}`);
                        }}
                        title={ws.name}
                        subtitle={`${ws.slug} · ${ws.plan}`}
                        actions={
                          active ? (
                            <CheckIcon
                              size={15}
                              weight="bold"
                              className="text-foreground dark:text-brand-accent"
                            />
                          ) : null
                        }
                      />
                    );
                  })}
                </ResourceList>
              </SectionCard>
            ) : null}

            <SectionCard
              flush
              icon={<PlugsConnectedIcon weight="duotone" />}
              title="Accounts & Servers"
              description="Connected Telpora Cloud and self-hosted server profiles."
              actions={
                <div className="flex items-center gap-1.5">
                  <Button
                    size="xs"
                    variant="outline"
                    onClick={() => setConnectServerModal(true)}
                  >
                    <PlusIcon size={13} />
                    Self-Hosted
                  </Button>
                  <Button size="xs" variant="ghost" onClick={() => setTokenModal(true)}>
                    <KeyIcon size={13} />
                    API Token
                  </Button>
                </div>
              }
            >
              <ResourceList contained={false}>
                {profiles.map((p) => (
                  <ResourceRow
                    key={p.name}
                    leading={
                      p.edition === "cloud" ? (
                        <CloudIcon
                          size={16}
                          weight="duotone"
                          className="text-foreground dark:text-brand-accent"
                        />
                      ) : (
                        <HardDrivesIcon size={16} weight="duotone" />
                      )
                    }
                    title={
                      <>
                        <span>{p.edition === "cloud" ? "Telpora Cloud" : p.name}</span>
                        {p.active ? <Badge variant="secondary">Active</Badge> : null}
                      </>
                    }
                    subtitle={<span className="font-mono">{p.server_url}</span>}
                    actions={
                      <div className="flex items-center gap-1.5">
                        {!p.active ? (
                          <Button
                            size="xs"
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
                          size="xs"
                          variant="ghost"
                          className="text-text-secondary hover:bg-destructive-soft hover:text-destructive"
                          onClick={() => setLogoutTarget(p)}
                        >
                          <SignOutIcon size={13} />
                          Sign Out
                        </Button>
                      </div>
                    }
                  />
                ))}
              </ResourceList>
            </SectionCard>
          </div>
        ) : pane === "mcp" ? (
          <McpSettings
            isCloud={activeSnapshot?.profile.edition === "cloud"}
            mcpClients={mcpClients}
            mcpPolicy={mcpPolicy}
            skillStatus={skillStatus}
            installingClient={installingClient}
            onInstallClient={handleInstallMcpClient}
            onUninstallClient={handleUninstallMcpClient}
            onSkillStatusChanged={setSkillStatus}
            onPolicyChanged={setMcpPolicy}
            onOpenConfirmPortModal={() => setConfirmPortModal(true)}
          />
        ) : pane === "assistant" ? (
          <AssistantSettings
            aiConfig={aiConfig}
            onAiConfigChanged={onAiConfigChanged}
          />
        ) : (
          <DecodersSettings
            decoders={decoders}
            initialDecoderToml={initialDecoderToml}
            onClearInitialDecoder={onClearInitialDecoder}
            onDecodersChanged={setDecoders}
            onReload={loadPaneData}
          />
        )}
      </SettingsLayout>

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
                const url =
                  raw.startsWith("http://") || raw.startsWith("https://") ? raw : `https://${raw}`;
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
        <div className="space-y-4">
          <TextInput
            label="Server URL"
            optional
            placeholder="Leave empty for Telpora Cloud"
            value={tokenUrlDraft}
            onChange={setTokenUrlDraft}
          />
          <PasswordInput
            label="API Token"
            placeholder="Paste your API token"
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
        description="Confirm that AI tools on this machine may expose this local port."
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setConfirmPortModal(false)}>
              Cancel
            </Button>
            <Button
              size="sm"
              onClick={async () => {
                if (typeof portDraft !== "number" || portDraft <= 0) return;
                try {
                  const next = await ipc.confirmMcpPort({
                    port: portDraft,
                    reason: portReason.trim() || "Manual override",
                    confirmation_phrase: portPhrase.trim(),
                  });
                  setMcpPolicy(next);
                  setConfirmPortModal(false);
                  setPortDraft("");
                  setPortReason("");
                  setPortPhrase("");
                  toast.success(`Port ${portDraft} override confirmed`);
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
        <div className="space-y-4">
          <PortInput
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
            label={`Type "ALLOW PORT ${portDraft || "<port>"}" to confirm`}
            placeholder={`ALLOW PORT ${portDraft || "5432"}`}
            value={portPhrase}
            onChange={setPortPhrase}
          />
        </div>
      </Modal>
    </div>
  );
}
