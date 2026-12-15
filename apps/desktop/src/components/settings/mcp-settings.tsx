import { useState } from "react";
import {
  CaretDownIcon,
  CheckIcon,
  CopyIcon,
  CpuIcon,
  ShieldCheckIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { AgentSkillStatus, McpClientStatus, McpPolicyState } from "@telpora/shared";
import {
  Badge,
  Button,
  SectionCard,
  SettingRow,
  StatusBadge,
  toast,
} from "@telpora/ui";
import { ipc, writeClipboardText } from "../../lib/ipc";
import { BrandLogo } from "../brand-logo";

interface McpRecipe {
  id: string;
  /** Matches `client.id` returned by `ipc.detectAiClients()` when 1-click install is available. */
  localClientId?: string;
  name: string;
  label: string;
  code: string;
  note?: string;
}

const LOCAL_MCP_CONFIG = JSON.stringify(
  {
    mcpServers: {
      telpora: {
        command: "telpora",
        args: ["mcp"],
      },
    },
  },
  null,
  2,
);

const MCP_RECIPES: McpRecipe[] = [
  {
    id: "claude-code",
    localClientId: "claude_code",
    name: "Claude Code",
    label: "Run in your terminal",
    code: "claude mcp add telpora -- telpora mcp",
    note: "Starts Telpora’s local MCP bridge automatically whenever Claude Code needs a tunnel.",
  },
  {
    id: "cursor",
    localClientId: "cursor",
    name: "Cursor",
    label: "Add to ~/.cursor/mcp.json",
    code: LOCAL_MCP_CONFIG,
    note: "Restart Cursor after saving, or use the one-click install button above.",
  },
  {
    id: "claude-desktop",
    localClientId: "claude_desktop",
    name: "Claude Desktop",
    label: "Add to claude_desktop_config.json",
    code: LOCAL_MCP_CONFIG,
    note: "Restart Claude Desktop to load Telpora tools.",
  },
  {
    id: "windsurf",
    localClientId: "windsurf",
    name: "Windsurf",
    label: "Add to ~/.codeium/windsurf/mcp_config.json",
    code: LOCAL_MCP_CONFIG,
  },
  {
    id: "vscode",
    localClientId: "vscode",
    name: "VS Code",
    label: "Run once to register with GitHub Copilot",
    code: `code --add-mcp '{"name":"telpora","command":"telpora","args":["mcp"]}'`,
    note: 'Or add it under "servers" in .vscode/mcp.json.',
  },
  {
    id: "codex",
    localClientId: "codex",
    name: "Codex",
    label: "Run in your terminal",
    code: "codex mcp add telpora -- telpora mcp",
  },
  {
    id: "zed",
    name: "Zed",
    label: "Add to Zed settings.json",
    code: JSON.stringify(
      {
        context_servers: {
          telpora: {
            source: "custom",
            command: { path: "telpora", args: ["mcp"] },
          },
        },
      },
      null,
      2,
    ),
  },
  {
    id: "other",
    name: "Other",
    label: "Generic MCP stdio config",
    code: LOCAL_MCP_CONFIG,
    note: "Any MCP client supporting stdio servers can run `telpora mcp`.",
  },
];

function CopyRow({ value }: { value: string }) {
  const [copied, setCopied] = useState(false);
  const handleCopy = async () => {
    await writeClipboardText(value).catch(() => {});
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };
  return (
    <div className="flex items-center gap-2">
      <code className="min-w-0 flex-1 truncate rounded-xl bg-surface-recessed px-3 py-2 font-mono text-xs text-text-heading">
        {value}
      </code>
      <Button size="sm" variant="outline" onClick={() => void handleCopy()}>
        {copied ? <CheckIcon size={13} weight="bold" /> : <CopyIcon size={13} />}
        {copied ? "Copied" : "Copy"}
      </Button>
    </div>
  );
}

function CopyBlock({ value }: { value: string }) {
  const [copied, setCopied] = useState(false);
  const handleCopy = async () => {
    await writeClipboardText(value).catch(() => {});
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };
  return (
    <div className="relative">
      <pre className="selectable overflow-x-auto rounded-xl bg-surface-recessed px-3.5 py-3 pr-20 font-mono text-xs leading-relaxed text-text-heading">
        {value}
      </pre>
      <Button
        size="xs"
        variant="outline"
        className="absolute top-2 right-2 bg-card"
        onClick={() => void handleCopy()}
      >
        {copied ? <CheckIcon size={12} weight="bold" /> : <CopyIcon size={12} />}
        {copied ? "Copied" : "Copy"}
      </Button>
    </div>
  );
}

export interface McpSettingsProps {
  isCloud: boolean;
  mcpClients: McpClientStatus[];
  mcpPolicy: McpPolicyState | null;
  skillStatus: AgentSkillStatus | null;
  installingClient: string | null;
  onInstallClient: (clientId: string) => Promise<void>;
  onUninstallClient: (clientId: string, displayName: string) => Promise<void>;
  onSkillStatusChanged: (next: AgentSkillStatus) => void;
  onPolicyChanged: (next: McpPolicyState) => void;
  onOpenConfirmPortModal: () => void;
}

export function McpSettings({
  isCloud,
  mcpClients,
  mcpPolicy,
  skillStatus,
  installingClient,
  onInstallClient,
  onUninstallClient,
  onSkillStatusChanged,
  onPolicyChanged,
  onOpenConfirmPortModal,
}: McpSettingsProps) {
  const [activeRecipeId, setActiveRecipeId] = useState(MCP_RECIPES[0].id);
  const [guideOpen, setGuideOpen] = useState(false);

  const configuredClients = mcpClients.filter((c) => c.installed);
  const hasConfigured = configuredClients.length > 0;
  const activeRecipe = MCP_RECIPES.find((r) => r.id === activeRecipeId) ?? MCP_RECIPES[0];

  const matchedLocalClient = activeRecipe.localClientId
    ? mcpClients.find(
        (c) =>
          c.id === activeRecipe.localClientId ||
          c.id.replace(/-/g, "_") === activeRecipe.localClientId,
      )
    : undefined;

  const renderClientGuide = () => (
    <div className="space-y-4">
      <div className="space-y-2.5">
        <p className="text-xs font-medium text-text-heading">Add to your AI client</p>
        <div className="flex flex-wrap gap-1.5">
          {MCP_RECIPES.map((recipe) => {
            const selected = recipe.id === activeRecipeId;
            const localMatch = recipe.localClientId
              ? mcpClients.find(
                  (c) =>
                    c.id === recipe.localClientId ||
                    c.id.replace(/-/g, "_") === recipe.localClientId,
                )
              : undefined;
            return (
              <button
                key={recipe.id}
                type="button"
                aria-pressed={selected}
                onClick={() => setActiveRecipeId(recipe.id)}
                className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition-colors ${
                  selected
                    ? "border-success/50 bg-success-soft text-text-heading"
                    : "border-border-subtle text-text-secondary hover:bg-surface-hover hover:text-text-heading"
                }`}
              >
                <BrandLogo
                  name={recipe.id === "other" ? "mcp" : recipe.id}
                  className="size-4"
                />
                <span>{recipe.name}</span>
                {localMatch?.installed ? (
                  <span className="size-1.5 rounded-full bg-success" title="Configured" />
                ) : null}
              </button>
            );
          })}
        </div>
      </div>

      {/* Selected client's recipe + 1-click install if available */}
      <div className="space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="text-xs font-medium text-text-heading">{activeRecipe.label}</p>
          {matchedLocalClient ? (
            matchedLocalClient.installed ? (
              <div className="flex items-center gap-2">
                <StatusBadge status="active" label="Configured" />
                <Button
                  size="xs"
                  variant="ghost"
                  onClick={() =>
                    void onUninstallClient(matchedLocalClient.id, matchedLocalClient.display_name)
                  }
                >
                  Remove
                </Button>
              </div>
            ) : (
              <Button
                size="xs"
                disabled={installingClient === matchedLocalClient.id}
                onClick={() => void onInstallClient(matchedLocalClient.id)}
              >
                {installingClient === matchedLocalClient.id
                  ? "Installing…"
                  : `Install for ${matchedLocalClient.display_name}`}
              </Button>
            )
          ) : null}
        </div>

        <CopyBlock value={activeRecipe.code} />

        {activeRecipe.note ? (
          <p className="text-xs leading-relaxed text-text-secondary">{activeRecipe.note}</p>
        ) : null}
      </div>

      {/* Endpoint / Command quick copy */}
      <div className="space-y-2 border-t border-border-subtle pt-4">
        <p className="text-xs font-medium text-text-heading">
          {isCloud ? "Hosted MCP Endpoint" : "Local MCP Command"}
        </p>
        <CopyRow value={isCloud ? "https://mcp.telpora.com/mcp" : "telpora mcp"} />
        <p className="text-xs text-text-secondary">
          {isCloud
            ? "Use the hosted endpoint for remote AI agents, or run `telpora mcp` locally to expose localhost ports."
            : "Run `telpora mcp` from any stdio-compatible MCP client to manage local tunnels."}
        </p>
      </div>
    </div>
  );

  return (
    <div className="space-y-5">
      {/* Openship-inspired MCP Connection Card */}
      <SectionCard
        icon={<BrandLogo name="mcp" className="size-[18px]" />}
        iconTone="success"
        title="Model Context Protocol (MCP)"
        description="Connect AI coding agents like Claude Code, Cursor, and Windsurf to expose local ports and inspect traffic."
      >
        <div className="space-y-4">
          {hasConfigured ? (
            <>
              {/* Connected Clients Lead */}
              <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
                {configuredClients.map((client) => (
                  <div
                    key={client.id}
                    className="flex items-center justify-between gap-3 px-4 py-3"
                  >
                    <div className="flex min-w-0 items-center gap-3">
                      <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-surface-recessed">
                        <BrandLogo name={client.id} className="size-4" fallback="robot" />
                      </span>
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <span className="text-[13px] font-medium text-text-heading">
                            {client.display_name}
                          </span>
                          <StatusBadge status="active" label="Connected" />
                        </div>
                        <p className="mt-0.5 truncate font-mono text-[11px] text-text-muted">
                          {client.config_path}
                        </p>
                      </div>
                    </div>
                    <Button
                      size="xs"
                      variant="outline"
                      onClick={() => void onUninstallClient(client.id, client.display_name)}
                    >
                      Remove
                    </Button>
                  </div>
                ))}
              </div>

              {/* Collapsible "Connect another client" */}
              <div className="overflow-hidden rounded-xl border border-border-subtle">
                <button
                  type="button"
                  onClick={() => setGuideOpen((o) => !o)}
                  aria-expanded={guideOpen}
                  className="flex w-full items-center justify-between gap-2 px-4 py-3 text-left transition-colors hover:bg-surface-hover"
                >
                  <span className="flex items-center gap-2 text-[13px] font-medium text-text-heading">
                    <ShieldCheckIcon size={16} weight="duotone" className="text-success" />
                    Connect another client
                  </span>
                  <CaretDownIcon
                    size={15}
                    className={`text-text-muted transition-transform ${guideOpen ? "rotate-180" : ""}`}
                  />
                </button>
                {guideOpen ? (
                  <div className="border-t border-border-subtle p-4">{renderClientGuide()}</div>
                ) : null}
              </div>
            </>
          ) : (
            renderClientGuide()
          )}

          {/* Optional Agent Skill Row */}
          {skillStatus ? (
            <div className="overflow-hidden rounded-xl bg-card-nested">
              <SettingRow
                title="Telpora Agent Skill"
                description={
                  skillStatus.installed
                    ? `Installed at ${skillStatus.path}`
                    : "Give AI agents step-by-step Telpora workflows and troubleshooting playbooks."
                }
                badge={
                  skillStatus.installed ? (
                    <StatusBadge status="active" label="Installed" />
                  ) : undefined
                }
                control={
                  <Button
                    size="xs"
                    variant="outline"
                    onClick={async () => {
                      const next = await ipc.installAgentSkill(true);
                      onSkillStatusChanged(next);
                      toast.success("Agent skill installed");
                    }}
                  >
                    {skillStatus.installed ? "Reinstall" : "Install"}
                  </Button>
                }
              />
            </div>
          ) : null}
        </div>
      </SectionCard>

      {/* Port Guardrails */}
      {mcpPolicy ? (
        <SectionCard
          icon={<CpuIcon weight="duotone" />}
          title="Port Guardrails"
          description="AI tools can't expose sensitive local ports unless you approve them here."
          actions={
            <Button size="xs" variant="outline" onClick={onOpenConfirmPortModal}>
              <ShieldCheckIcon size={13} />
              Allow Blocked Port
            </Button>
          }
        >
          <div className="space-y-3 text-xs text-text-secondary">
            <p className="leading-relaxed">
              MCP tunnels are restricted to{" "}
              <code className="font-mono text-text-heading">localhost</code> and close automatically
              after{" "}
              <strong className="font-medium text-text-heading">
                {mcpPolicy.default_ttl_minutes} minutes
              </strong>
              . Sensitive ports (SSH, databases, Redis) stay blocked unless you allow them below.
            </p>
            {mcpPolicy.overrides.length > 0 ? (
              <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
                {mcpPolicy.overrides.map((ov) => (
                  <div
                    key={ov.port}
                    className="flex items-center justify-between gap-3 px-4 py-2.5"
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      <Badge variant="secondary" className="font-mono text-[11px]">
                        :{ov.port}
                      </Badge>
                      <span className="truncate text-text-secondary">{ov.reason}</span>
                    </div>
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      title={`Revoke override for port ${ov.port}`}
                      className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                      onClick={async () => {
                        const next = await ipc.revokeMcpPort(ov.port);
                        onPolicyChanged(next);
                        toast.success(`Revoked override for port ${ov.port}`);
                      }}
                    >
                      <TrashIcon size={14} />
                    </Button>
                  </div>
                ))}
              </div>
            ) : null}
          </div>
        </SectionCard>
      ) : null}
    </div>
  );
}
