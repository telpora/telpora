import { useCallback, useEffect, useState } from "react";
import {
  CheckCircleIcon,
  PlugsIcon,
  RobotIcon,
  ShieldCheckIcon,
  SparkleIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type {
  AgentSkillStatus,
  AiCopilotConfig,
  AiProvider,
  McpClientStatus,
  McpPolicyState,
} from "@telpora/shared";
import {
  Badge,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Modal,
  NumberInput,
  PageHeader,
  PasswordInput,
  SelectInput,
  StatusBadge,
  SwitchInput,
  TextInput,
  toast,
} from "@telpora/ui";
import { ipc } from "../lib/ipc";

interface McpPageProps {
  aiConfig: AiCopilotConfig | null;
  onAiConfigChanged: () => void;
}

export function McpPage({ aiConfig, onAiConfigChanged }: McpPageProps) {
  const [clients, setClients] = useState<McpClientStatus[]>([]);
  const [skillLocal, setSkillLocal] = useState<AgentSkillStatus | null>(null);
  const [skillGlobal, setSkillGlobal] = useState<AgentSkillStatus | null>(null);
  const [policy, setPolicy] = useState<McpPolicyState | null>(null);
  const [readOnlyInstall, setReadOnlyInstall] = useState(false);

  // OOB port override modal
  const [portModalOpen, setPortModalOpen] = useState(false);
  const [overridePort, setOverridePort] = useState<number | "">(5432);
  const [overrideReason, setOverrideReason] = useState("");
  const [overridePhrase, setOverridePhrase] = useState("");

  // BYOK AI Copilot form
  const [aiEnabled, setAiEnabled] = useState(aiConfig?.enabled ?? false);
  const [aiProvider, setAiProvider] = useState<string>(aiConfig?.provider ?? "openai");
  const [aiModel, setAiModel] = useState(aiConfig?.model ?? "gpt-4o-mini");
  const [aiBaseUrl, setAiBaseUrl] = useState(aiConfig?.base_url ?? "");
  const [aiApiKey, setAiApiKey] = useState("");
  const [testingAi, setTestingAi] = useState(false);

  const load = useCallback(async () => {
    const [c, sl, sg, pol] = await Promise.all([
      ipc.detectAiClients().catch(() => []),
      ipc.getAgentSkillStatus(false).catch(() => null),
      ipc.getAgentSkillStatus(true).catch(() => null),
      ipc.getMcpPolicy().catch(() => null),
    ]);
    setClients(c);
    setSkillLocal(sl);
    setSkillGlobal(sg);
    setPolicy(pol);
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (!aiConfig) return;
    setAiEnabled(aiConfig.enabled);
    setAiProvider(aiConfig.provider);
    setAiModel(aiConfig.model);
    setAiBaseUrl(aiConfig.base_url ?? "");
  }, [aiConfig]);

  const handleConfirmPort = async () => {
    if (typeof overridePort !== "number") return;
    try {
      const next = await ipc.confirmMcpPort({
        port: overridePort,
        reason: overrideReason.trim() || "Developer confirmed in Desktop",
        confirmation_phrase: overridePhrase.trim(),
      });
      setPolicy(next);
      setPortModalOpen(false);
      setOverrideReason("");
      setOverridePhrase("");
      toast.success(`Authorized OOB override for port ${overridePort}`);
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleSaveAi = async () => {
    try {
      await ipc.saveAiCopilotConfig({
        enabled: aiEnabled,
        provider: aiProvider as AiProvider,
        model: aiModel.trim() || "gpt-4o-mini",
        base_url: aiBaseUrl.trim() || null,
        api_key: aiApiKey.trim() ? aiApiKey.trim() : null,
      });
      setAiApiKey("");
      toast.success("BYOK AI Copilot saved (API key stored in OS Keychain)");
      onAiConfigChanged();
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleTestAi = async () => {
    setTestingAi(true);
    try {
      const res = await ipc.testAiCopilotConnection();
      toast.success(`BYOK AI connection OK: ${res}`);
    } catch (err) {
      toast.error(String(err));
    } finally {
      setTestingAi(false);
    }
  };

  return (
    <div className="space-y-6">
      <PageHeader
        title="MCP Server & AI Copilot"
        description="Connect AI coding agents to your local workspace and configure an optional AI Copilot."
      />

      {/* 1-Click AI IDE MCP Installer */}
      <Card>
        <CardHeader className="flex flex-row flex-wrap items-center justify-between gap-4">
          <div>
            <CardTitle className="flex items-center gap-2 text-base">
              <RobotIcon className="size-4 text-brand-accent" />
              1-Click AI IDE MCP Setup
            </CardTitle>
            <CardDescription>
              Automatically register `telpora mcp` in your AI coding clients.
            </CardDescription>
          </div>
          <SwitchInput
            label="Install in Read-Only mode"
            checked={readOnlyInstall}
            onChange={setReadOnlyInstall}
          />
        </CardHeader>
        <CardContent className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
          {clients.map((client) => (
            <div
              key={client.id}
              className="flex flex-col justify-between gap-3 rounded-xl border border-border bg-background/60 p-3.5"
            >
              <div className="space-y-1">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-sm font-semibold">{client.display_name}</span>
                  <StatusBadge
                    status={client.installed ? "active" : client.detected ? "pending" : "inactive"}
                    label={
                      client.installed
                        ? client.read_only
                          ? "Installed (RO)"
                          : "Installed"
                        : client.detected
                          ? "Detected"
                          : "Not found"
                    }
                  />
                </div>
                <p className="truncate font-mono text-[10px] text-muted-foreground">
                  {client.config_path}
                </p>
              </div>
              <div className="flex items-center justify-end gap-2">
                {client.installed ? (
                  <Button
                    size="xs"
                    variant="outline"
                    onClick={() =>
                      void ipc
                        .uninstallAiClientMcp(client.id)
                        .then(() => {
                          toast.success(`Removed MCP from ${client.display_name}`);
                          return load();
                        })
                        .catch((e) => toast.error(String(e)))
                    }
                  >
                    Uninstall
                  </Button>
                ) : (
                  <Button
                    size="xs"
                    onClick={() =>
                      void ipc
                        .installAiClientMcp(client.id, readOnlyInstall)
                        .then(() => {
                          toast.success(`Installed Telpora MCP in ${client.display_name}`);
                          return load();
                        })
                        .catch((e) => toast.error(String(e)))
                    }
                  >
                    <PlugsIcon className="size-3.5" />
                    Install MCP
                  </Button>
                )}
              </div>
            </div>
          ))}
        </CardContent>
      </Card>

      {/* Agent Skill + OOB Port Allowlist */}
      <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2 text-base">
              <ShieldCheckIcon className="size-4 text-brand-accent" />
              OOB Sensitive Port Overrides
            </CardTitle>
            <CardDescription>
              Hard-blocked ports ({policy?.hard_blocked_ports.join(", ") || "22, 3306, 5432, 6379, ..."})
              require explicit human confirmation — file edits alone can never unlock a port.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <div className="flex justify-end">
              <Button size="sm" variant="outline" onClick={() => setPortModalOpen(true)}>
                Confirm Port Override
              </Button>
            </div>
            <div className="divide-y divide-border rounded-xl border border-border">
              {!policy || policy.overrides.length === 0 ? (
                <p className="p-4 text-xs text-muted-foreground">
                  No sensitive ports overridden (default security blocks active).
                </p>
              ) : (
                policy.overrides.map((o) => (
                  <div
                    key={o.port}
                    className="flex items-center justify-between gap-2 px-3.5 py-2.5 text-xs"
                  >
                    <div>
                      <span className="font-mono font-semibold">localhost:{o.port}</span>
                      <p className="text-muted-foreground">{o.reason}</p>
                    </div>
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      onClick={() =>
                        void ipc
                          .revokeMcpPort(o.port)
                          .then((next) => {
                            setPolicy(next);
                            toast.success(`Revoked override for port ${o.port}`);
                          })
                          .catch((e) => toast.error(String(e)))
                      }
                    >
                      <TrashIcon className="size-3.5 text-destructive" />
                    </Button>
                  </div>
                ))
              )}
            </div>

            <div className="border-t border-border pt-3">
              <div className="mb-2 text-xs font-semibold">Telpora Agent Skill (`SKILL.md`)</div>
              <div className="flex flex-wrap gap-2">
                <Button
                  size="xs"
                  variant="outline"
                  onClick={() =>
                    void ipc.installAgentSkill(false).then((s) => {
                      setSkillLocal(s);
                      toast.success("Installed workspace SKILL.md");
                    })
                  }
                >
                  <CheckCircleIcon className="size-3.5" />
                  {skillLocal?.installed ? "Reinstall Workspace Skill" : "Install Workspace Skill"}
                </Button>
                <Button
                  size="xs"
                  variant="outline"
                  onClick={() =>
                    void ipc.installAgentSkill(true).then((s) => {
                      setSkillGlobal(s);
                      toast.success("Installed global ~/.agents/skills/telpora/SKILL.md");
                    })
                  }
                >
                  <CheckCircleIcon className="size-3.5" />
                  {skillGlobal?.installed ? "Reinstall Global Skill" : "Install Global Skill"}
                </Button>
              </div>
            </div>
          </CardContent>
        </Card>

        {/* BYOK Local AI Copilot */}
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2 text-base">
              <SparkleIcon className="size-4 text-brand-accent" />
              BYOK Local AI Copilot
            </CardTitle>
            <CardDescription>
              Power inline Explain Error, Generate Mock, Generate Decoder, and Generate Stack with your own API key stored in OS Keychain.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <SwitchInput
              label="Enable BYOK AI Copilot"
              hint="All requests sent to your LLM pass through mandatory secret redaction."
              checked={aiEnabled}
              onChange={setAiEnabled}
            />
            <SelectInput
              label="Provider"
              value={aiProvider}
              onChange={setAiProvider}
              options={[
                { value: "openai", label: "OpenAI" },
                { value: "anthropic", label: "Anthropic Claude" },
                { value: "gemini", label: "Google Gemini" },
                { value: "openai_compatible", label: "OpenAI-Compatible (Ollama / OpenRouter)" },
              ]}
            />
            <TextInput
              label="Model"
              value={aiModel}
              onChange={setAiModel}
              placeholder="gpt-4o-mini / claude-3-5-sonnet-latest / gemini-2.5-flash"
            />
            <TextInput
              label="Custom Base URL"
              optional
              value={aiBaseUrl}
              onChange={setAiBaseUrl}
              placeholder="http://127.0.0.1:11434/v1"
            />
            <PasswordInput
              label="API Key"
              optional
              hint={
                aiConfig?.api_key_configured
                  ? "An API key is already stored in Keychain. Leave blank to keep it."
                  : "Not yet stored in OS Keychain."
              }
              value={aiApiKey}
              onChange={setAiApiKey}
              placeholder="sk-... / AIza..."
            />
            <div className="flex items-center justify-between pt-2">
              <Badge variant={aiConfig?.api_key_configured ? "secondary" : "outline"}>
                {aiConfig?.api_key_configured ? "Keychain Key Stored" : "No Key Stored"}
              </Badge>
              <div className="flex items-center gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  disabled={testingAi}
                  onClick={() => void handleTestAi()}
                >
                  {testingAi ? "Testing…" : "Test"}
                </Button>
                <Button size="sm" onClick={() => void handleSaveAi()}>
                  Save Copilot
                </Button>
              </div>
            </div>
          </CardContent>
        </Card>
      </div>

      <Modal
        open={portModalOpen}
        onOpenChange={setPortModalOpen}
        title="Out-of-Band Human Port Confirmation"
        description={`To unlock a hard-blocked port for MCP, type exactly: ALLOW PORT ${overridePort || "<port>"}`}
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="outline" onClick={() => setPortModalOpen(false)}>
              Cancel
            </Button>
            <Button onClick={() => void handleConfirmPort()}>Authorize Port</Button>
          </div>
        }
      >
        <div className="space-y-3">
          <NumberInput label="Port" value={overridePort} onChange={setOverridePort} />
          <TextInput
            label="Reason"
            value={overrideReason}
            onChange={setOverrideReason}
            placeholder="Local Postgres debugging"
          />
          <TextInput
            label="Confirmation Phrase"
            value={overridePhrase}
            onChange={setOverridePhrase}
            placeholder={`ALLOW PORT ${overridePort || 5432}`}
          />
        </div>
      </Modal>
    </div>
  );
}
