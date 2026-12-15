import { useEffect, useState } from "react";
import {
  ArrowRightIcon,
  ArrowUpRightIcon,
  CodeIcon,
  FlaskIcon,
  SparkleIcon,
  StackIcon,
  WaveformIcon,
} from "@phosphor-icons/react";
import type { AiCopilotConfig, AiProvider } from "@telpora/shared";
import {
  AlertBanner,
  Button,
  ConfirmDialog,
  Modal,
  PasswordInput,
  TextInput,
  toast,
} from "@telpora/ui";
import { ipc } from "../../lib/ipc";
import { BrandLogo } from "../brand-logo";

const PROVIDERS: Array<{
  id: AiProvider;
  name: string;
  subtitle: string;
  defaultModel: string;
}> = [
  {
    id: "openai",
    name: "OpenAI",
    subtitle: "GPT-4o, GPT-4o mini, o3",
    defaultModel: "gpt-4o-mini",
  },
  {
    id: "anthropic",
    name: "Anthropic",
    subtitle: "Claude Sonnet & Haiku",
    defaultModel: "claude-3-5-sonnet-latest",
  },
  {
    id: "gemini",
    name: "Google Gemini",
    subtitle: "Gemini 2.5 Flash & Pro",
    defaultModel: "gemini-2.5-flash",
  },
  {
    id: "openai_compatible",
    name: "Ollama / Local",
    subtitle: "Local or OpenAI-compatible",
    defaultModel: "llama3.2",
  },
];

const CAPABILITIES = [
  {
    icon: WaveformIcon,
    title: "Explain Requests",
    description: "Diagnose 4xx/5xx errors and webhook payloads in Traffic Inspector.",
  },
  {
    icon: CodeIcon,
    title: "Generate Mocks",
    description: "Turn captured responses into local mocks or custom decoders.",
  },
  {
    icon: StackIcon,
    title: "Draft Stacks",
    description: "Describe your local services to generate a telpora.toml stack.",
  },
];

export interface AssistantSettingsProps {
  aiConfig: AiCopilotConfig | null;
  onAiConfigChanged: (next: AiCopilotConfig) => void;
}

export function AssistantSettings({
  aiConfig,
  onAiConfigChanged,
}: AssistantSettingsProps) {
  const [enabled, setEnabled] = useState(aiConfig?.enabled ?? false);
  const [provider, setProvider] = useState<AiProvider>(aiConfig?.provider ?? "openai");
  const [model, setModel] = useState(aiConfig?.model ?? "gpt-4o-mini");
  const [baseUrl, setBaseUrl] = useState(aiConfig?.base_url ?? "");
  const [apiKey, setApiKey] = useState("");

  // Provider configuration modal (Openship pattern)
  const [configModalOpen, setConfigModalOpen] = useState(false);
  const [modalProvider, setModalProvider] = useState<AiProvider>(aiConfig?.provider ?? "openai");
  const [modalModel, setModalModel] = useState(aiConfig?.model ?? "gpt-4o-mini");
  const [modalBaseUrl, setModalBaseUrl] = useState(aiConfig?.base_url ?? "");
  const [modalApiKey, setModalApiKey] = useState("");

  const [disableConfirmOpen, setDisableConfirmOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<{ ok: boolean; message: string } | null>(null);

  useEffect(() => {
    if (aiConfig) {
      setEnabled(aiConfig.enabled);
      setProvider(aiConfig.provider);
      setModel(aiConfig.model);
      setBaseUrl(aiConfig.base_url ?? "");
    }
  }, [aiConfig]);

  const activeProviderDef = PROVIDERS.find((p) => p.id === provider) ?? PROVIDERS[0];

  const openProviderModal = (targetProvider: AiProvider) => {
    const def = PROVIDERS.find((p) => p.id === targetProvider) ?? PROVIDERS[0];
    setModalProvider(targetProvider);
    setModalModel(targetProvider === provider && model ? model : def.defaultModel);
    setModalBaseUrl(targetProvider === provider ? baseUrl : "");
    setModalApiKey(apiKey);
    setTestResult(null);
    setConfigModalOpen(true);
  };

  const handleSaveProvider = async () => {
    setSaving(true);
    try {
      const saved = await ipc.saveAiCopilotConfig({
        enabled: true,
        provider: modalProvider,
        model: modalModel.trim() || "gpt-4o-mini",
        base_url: modalBaseUrl.trim() || null,
        api_key: modalApiKey.trim() || null,
      });
      setEnabled(saved.enabled);
      setProvider(saved.provider);
      setModel(saved.model);
      setBaseUrl(saved.base_url ?? "");
      setApiKey("");
      setModalApiKey("");
      setTestResult(null);
      setConfigModalOpen(false);
      onAiConfigChanged(saved);
      toast.success("Assistant configured");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleDisable = async () => {
    setSaving(true);
    try {
      const saved = await ipc.saveAiCopilotConfig({
        enabled: false,
        provider,
        model: model.trim() || "gpt-4o-mini",
        base_url: baseUrl.trim() || null,
        api_key: null,
      });
      setEnabled(false);
      setDisableConfirmOpen(false);
      setTestResult(null);
      onAiConfigChanged(saved);
      toast.success("Assistant disabled");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleTest = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      const res = await ipc.testAiCopilotConnection();
      setTestResult({ ok: true, message: res || "Connection succeeded" });
      toast.success("Assistant connection verified");
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setTestResult({ ok: false, message: msg });
      toast.error(msg);
    } finally {
      setTesting(false);
    }
  };

  const modalProviderDef = PROVIDERS.find((p) => p.id === modalProvider) ?? PROVIDERS[0];

  return (
    <div className="space-y-5">
      {/* Hero Card — mirrors Openship AssistantSettings.tsx */}
      <section className="rounded-2xl bg-card p-5 sm:p-6">
        <div className="flex items-start gap-4">
          <span className="flex size-11 shrink-0 items-center justify-center rounded-xl bg-brand-accent-soft text-foreground dark:text-brand-accent">
            <SparkleIcon size={22} weight="duotone" />
          </span>
          <div className="min-w-0">
            <h2 className="text-[16px] font-semibold tracking-tight text-text-heading">
              Your assistant
            </h2>
            <p className="mt-1.5 max-w-xl text-xs leading-relaxed text-text-secondary">
              Connect your own AI model to explain captured traffic, generate local mocks, and draft
              multi-tunnel stacks. Secrets are scrubbed automatically before leaving your machine.
            </p>
          </div>
        </div>

        {!enabled ? (
          <div className="mt-5">
            <Button size="sm" onClick={() => openProviderModal(provider)}>
              Enable assistant
              <ArrowRightIcon size={14} />
            </Button>
          </div>
        ) : (
          <div className="mt-5 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl bg-card-nested px-4 py-3">
              <div className="flex min-w-0 items-center gap-3">
                <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-surface-recessed">
                  <BrandLogo name={activeProviderDef.id} className="size-4" />
                </span>
                <div className="min-w-0">
                  <p className="truncate text-[13px] font-medium text-text-heading">
                    {activeProviderDef.name}
                  </p>
                  <p className="truncate font-mono text-[11px] text-text-secondary">{model}</p>
                </div>
              </div>
              <div className="flex items-center gap-2">
                <Button
                  size="xs"
                  variant="outline"
                  disabled={testing}
                  onClick={() => void handleTest()}
                >
                  <FlaskIcon size={13} />
                  {testing ? "Testing…" : "Test connection"}
                </Button>
                <Button
                  size="xs"
                  variant="ghost"
                  onClick={() => openProviderModal(provider)}
                >
                  Configure
                </Button>
              </div>
            </div>

            {testResult ? (
              <AlertBanner
                variant={testResult.ok ? "success" : "destructive"}
                title={testResult.ok ? "Connection verified" : "Connection failed"}
                description={testResult.message}
              />
            ) : null}
          </div>
        )}
      </section>

      {/* Connected Providers Grid (when enabled — exact Openship pattern) */}
      {enabled ? (
        <section className="rounded-2xl bg-card p-5 sm:p-6">
          <h3 className="text-[14.5px] font-semibold tracking-tight text-text-heading">
            Connected providers
          </h3>
          <p className="mt-1 text-xs text-text-secondary">
            Traffic explanations, mock generation, and stack drafts use your active provider.
          </p>
          <div className="mt-4 grid gap-3 sm:grid-cols-2">
            {PROVIDERS.map((p) => {
              const isActive = provider === p.id;
              return (
                <button
                  key={p.id}
                  type="button"
                  onClick={() => openProviderModal(p.id)}
                  className="flex items-center gap-3 rounded-xl bg-card-nested p-4 text-left transition-colors hover:bg-surface-hover"
                >
                  <span className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-surface-recessed">
                    <BrandLogo name={p.id} className="size-5" />
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="block text-[13px] font-medium text-text-heading">
                      {p.name}
                    </span>
                    <span className="mt-0.5 block truncate text-xs text-text-secondary">
                      {isActive
                        ? `Connected · ${model}`
                        : "Connect provider"}
                    </span>
                  </span>
                  <ArrowUpRightIcon size={15} className="shrink-0 text-text-muted" />
                </button>
              );
            })}
          </div>
        </section>
      ) : null}

      {/* Capabilities Card */}
      <section className="rounded-2xl bg-card p-5 sm:p-6">
        <h3 className="text-[14.5px] font-semibold tracking-tight text-text-heading">
          What your assistant can do
        </h3>
        <p className="mt-1 text-xs text-text-secondary">
          Available right inside Traffic Inspector, Stacks, and Decoders once enabled.
        </p>
        <div className="mt-4 grid gap-3 sm:grid-cols-3">
          {CAPABILITIES.map((cap) => {
            const Icon = cap.icon;
            return (
              <div key={cap.title} className="rounded-xl bg-card-nested p-3.5">
                <div className="flex items-center gap-2 text-xs font-semibold text-text-heading">
                  <Icon size={15} weight="duotone" className="text-text-muted" />
                  <span>{cap.title}</span>
                </div>
                <p className="mt-1.5 text-[11.5px] leading-relaxed text-text-secondary">
                  {cap.description}
                </p>
              </div>
            );
          })}
        </div>
      </section>

      {/* Disable Assistant Card (bottom, only when enabled — exact Openship pattern) */}
      {enabled ? (
        <section className="flex flex-wrap items-center justify-between gap-4 rounded-2xl bg-card p-5 sm:p-6">
          <div>
            <h3 className="text-[13.5px] font-semibold text-text-heading">Disable assistant</h3>
            <p className="mt-1 text-xs text-text-secondary">
              Turns off AI traffic explanations, mock generation, and stack drafting.
            </p>
          </div>
          <Button
            size="sm"
            variant="secondary"
            disabled={saving}
            onClick={() => setDisableConfirmOpen(true)}
          >
            Disable assistant
          </Button>
        </section>
      ) : null}

      {/* Provider Configuration Modal */}
      <Modal
        open={configModalOpen}
        onOpenChange={setConfigModalOpen}
        title={`Connect ${modalProviderDef.name}`}
        description="Choose your model and credentials. API keys are stored securely on this device."
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setConfigModalOpen(false)}>
              Cancel
            </Button>
            <Button size="sm" disabled={saving} onClick={() => void handleSaveProvider()}>
              {saving ? "Saving…" : enabled ? "Save provider" : "Enable assistant"}
            </Button>
          </div>
        }
      >
        <div className="space-y-4">
          <div className="grid grid-cols-2 gap-2">
            {PROVIDERS.map((p) => {
              const selected = modalProvider === p.id;
              return (
                <button
                  key={p.id}
                  type="button"
                  onClick={() => {
                    setModalProvider(p.id);
                    setModalModel(p.id === provider && model ? model : p.defaultModel);
                  }}
                  className={`flex items-center gap-2.5 rounded-xl border px-3 py-2.5 text-left transition-colors ${
                    selected
                      ? "border-foreground/25 bg-surface-active text-text-heading"
                      : "border-transparent bg-card-nested text-text-secondary hover:bg-surface-hover"
                  }`}
                >
                  <BrandLogo name={p.id} className="size-4" />
                  <span className="truncate text-xs font-medium">{p.name}</span>
                </button>
              );
            })}
          </div>

          <TextInput
            label="Model"
            value={modalModel}
            onChange={setModalModel}
            placeholder={modalProviderDef.defaultModel}
          />

          <PasswordInput
            label="API Key"
            placeholder={
              aiConfig?.api_key_configured && modalProvider === provider
                ? "Stored securely (leave blank to keep)"
                : modalProvider === "openai_compatible"
                  ? "Optional for local Ollama"
                  : "Paste your API key"
            }
            value={modalApiKey}
            onChange={setModalApiKey}
          />

          {modalProvider === "openai_compatible" ? (
            <TextInput
              label="Base URL"
              placeholder="http://localhost:11434/v1"
              value={modalBaseUrl}
              onChange={setModalBaseUrl}
            />
          ) : null}
        </div>
      </Modal>

      {/* Disable Confirmation Dialog */}
      <ConfirmDialog
        open={disableConfirmOpen}
        onOpenChange={setDisableConfirmOpen}
        title="Disable your assistant?"
        description="AI traffic explanations, mock generation, and stack drafting will be paused until you enable the assistant again."
        confirmLabel="Disable assistant"
        onConfirm={() => void handleDisable()}
      />
    </div>
  );
}
