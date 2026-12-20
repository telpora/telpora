import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ArrowCounterClockwiseIcon,
  ArrowSquareOutIcon,
  ArrowsClockwiseIcon,
  BookmarkSimpleIcon,
  CodeIcon,
  CopyIcon,
  FileCodeIcon,
  FloppyDiskIcon,
  FolderOpenIcon,
  HeartbeatIcon,
  LinkIcon,
  MagnifyingGlassIcon,
  PlayIcon,
  PlusIcon,
  SparkleIcon,
  SquaresFourIcon,
  StopIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import {
  STACK_TOML_SCHEMA,
  type AiCopilotConfig,
  type ManagedTunnel,
  type ProfileRecord,
  type ProfileSnapshot,
  type ProjectConfig,
  type SavedStack,
  type StackPresetRecord,
  type TargetHealth,
  type TomlDiagnostic,
} from "@telpora/shared";
import {
  Badge,
  Button,
  CodeInput,
  ConfirmDialog,
  CopyButton,
  Disclosure,
  EmptyState,
  FeatureIllustration,
  Modal,
  PageHeader,
  ResourceList,
  ResourceRow,
  SectionCard,
  SegmentedControl,
  SelectInput,
  StatusBadge,
  StatusDot,
  TextInput,
  UnderlineTabs,
  toast,
} from "@telpora/ui";
import { PresetLibrary } from "../components/stacks/preset-library";
import { SavePresetModal } from "../components/stacks/save-preset-modal";
import { StackVisualEditor } from "../components/stacks/stack-visual-editor";
import {
  ipc,
  openExternalUrl,
  pickFolderDialog,
  pickTomlFileDialog,
  writeClipboardText,
} from "../lib/ipc";
import { isWindows } from "../lib/platform";

const STARTER_TOML = `name = "my-app"

[tunnels.web]
kind = "http"
target = "3000"
prevent_cors = true
env_key = "NEXT_PUBLIC_APP_URL"

[tunnels.api]
kind = "http"
target = "8000"
prevent_cors = true
env_key = "NEXT_PUBLIC_API_URL"
`;

interface StacksPageProps {
  savedStacks: SavedStack[];
  presets: StackPresetRecord[];
  tunnels: ManagedTunnel[];
  profiles: ProfileRecord[];
  activeSnapshot: ProfileSnapshot | null;
  aiConfig: AiCopilotConfig | null;
  onRefreshStacks: () => void;
  onRefreshPresets: (force?: boolean) => void;
  onInspectStack: (scopeKey: string) => void;
}

export function StacksPage({
  savedStacks,
  presets,
  tunnels,
  profiles,
  activeSnapshot,
  aiConfig,
  onRefreshStacks,
  onRefreshPresets,
  onInspectStack,
}: StacksPageProps) {
  const [activeTab, setActiveTab] = useState<"stacks" | "presets">("stacks");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [pendingSelectId, setPendingSelectId] = useState<string | null>(null);
  const [editorMode, setEditorMode] = useState<"visual" | "toml">("visual");

  // Working editor buffer for the currently selected (or draft) stack
  const [draftName, setDraftName] = useState("my-app");
  const [draftDescription, setDraftDescription] = useState("");
  const [draftProfile, setDraftProfile] = useState<string>("__active__");
  const [draftFilePath, setDraftFilePath] = useState<string | null>(null);
  const [draftPresetSlug, setDraftPresetSlug] = useState<string | null>(null);
  const [draftToml, setDraftToml] = useState(STARTER_TOML);
  const [parsed, setParsed] = useState<ProjectConfig | null>(null);
  const [tomlDiagnostics, setTomlDiagnostics] = useState<TomlDiagnostic[]>([]);
  const [dirty, setDirty] = useState(false);

  const [saving, setSaving] = useState(false);
  const [busyStackId, setBusyStackId] = useState<string | null>(null);
  const [refreshingPresets, setRefreshingPresets] = useState(false);
  const [health, setHealth] = useState<TargetHealth[]>([]);
  const [checkingHealth, setCheckingHealth] = useState(false);

  const [deleteTarget, setDeleteTarget] = useState<SavedStack | null>(null);
  const [presetModalOpen, setPresetModalOpen] = useState(false);
  const [editingPreset, setEditingPreset] = useState<StackPresetRecord | null>(null);
  const [presetSeed, setPresetSeed] = useState<{
    slug?: string;
    name?: string;
    description?: string;
    category?: string;
    tags?: string[];
    toml?: string;
  } | null>(null);

  const [aiOpen, setAiOpen] = useState(false);
  const [aiPrompt, setAiPrompt] = useState("Expose my local frontend and backend API servers");
  const [aiBusy, setAiBusy] = useState(false);

  const isCloudProfile = activeSnapshot?.profile.edition === "cloud";

  const selectedStack = useMemo(
    () => savedStacks.find((s) => s.id === selectedId) ?? null,
    [savedStacks, selectedId],
  );

  // Auto-select first saved stack when list populates
  useEffect(() => {
    if (!selectedId && savedStacks.length > 0) {
      setSelectedId(savedStacks[0].id);
    } else if (
      selectedId &&
      savedStacks.length > 0 &&
      !savedStacks.some((s) => s.id === selectedId)
    ) {
      setSelectedId(savedStacks[0].id);
    }
  }, [savedStacks, selectedId]);

  const validateToml = useCallback(async (src: string) => {
    try {
      const cfg = await ipc.parseStackToml(src);
      setParsed(cfg);
      return cfg;
    } catch {
      setParsed(null);
      return null;
    }
  }, []);

  const hydrateDraftFromStack = useCallback(
    (stack: SavedStack) => {
      setDraftName(stack.name);
      setDraftDescription(stack.description);
      setDraftProfile(stack.profile ?? "__active__");
      setDraftFilePath(stack.file_path ?? null);
      setDraftPresetSlug(stack.preset_slug ?? null);
      setDraftToml(stack.toml);
      setDirty(false);
      void validateToml(stack.toml);
    },
    [validateToml],
  );

  // Load selected stack into editor buffer
  useEffect(() => {
    if (!selectedStack) {
      void validateToml(draftToml);
      setHealth([]);
      return;
    }
    hydrateDraftFromStack(selectedStack);
    setCheckingHealth(true);
    void ipc
      .probeStackHealth(selectedStack.id)
      .then(setHealth)
      .catch(() => setHealth([]))
      .finally(() => setCheckingHealth(false));
  }, [selectedStack?.id, selectedStack?.updated_at_ms]);

  const requestSelectStack = (id: string) => {
    if (id === selectedId) return;
    if (dirty) {
      setPendingSelectId(id);
      return;
    }
    setSelectedId(id);
  };

  const runningByStackId = useMemo(() => {
    const map = new Map<string, ManagedTunnel>();
    for (const t of tunnels) {
      if (t.stack_id) map.set(t.stack_id, t);
    }
    return map;
  }, [tunnels]);

  const selectedRunning = selectedStack ? runningByStackId.get(selectedStack.id) ?? null : null;

  const handleVisualChange = async (nextCfg: ProjectConfig) => {
    setParsed(nextCfg);
    setDirty(true);
    try {
      const formatted = await ipc.formatStackToml(nextCfg);
      setDraftToml(formatted);
    } catch {
      // Ignore transient format error
    }
  };

  const lintStackToml = useCallback((raw: string) => ipc.validateToml("stack", raw), []);

  const handleDiagnosticsChange = useCallback(
    (diags: TomlDiagnostic[]) => {
      setTomlDiagnostics(diags);
      const firstErr = diags.find((d) => d.severity === "error");
      if (firstErr) {
        setParsed(null);
      } else {
        void ipc
          .parseStackToml(draftToml)
          .then(setParsed)
          .catch(() => {});
      }
    },
    [draftToml],
  );

  const handleTomlChange = (nextRaw: string) => {
    setDraftToml(nextRaw);
    setDirty(true);
  };

  const handleSaveCurrent = async (writeToDisk = false): Promise<SavedStack | null> => {
    const freshDiags = await ipc.validateToml("stack", draftToml);
    setTomlDiagnostics(freshDiags);
    const firstErr = freshDiags.find((d) => d.severity === "error");
    if (firstErr) {
      toast.error(
        `Line ${firstErr.line}:${firstErr.column} — ${firstErr.message}${firstErr.hint ? ` (${firstErr.hint})` : ""}`,
      );
      return null;
    }
    const cfg = await validateToml(draftToml);
    if (!cfg) {
      toast.error("Fix TOML validation errors before saving");
      return null;
    }
    setSaving(true);
    try {
      const saved = await ipc.saveStack({
        id: selectedStack?.id ?? null,
        name: draftName.trim() || cfg.name || "my-stack",
        description: draftDescription.trim(),
        toml: draftToml,
        file_path: draftFilePath,
        profile: draftProfile === "__active__" ? null : draftProfile,
        preset_slug: draftPresetSlug,
        write_to_disk: writeToDisk,
      });
      setSelectedId(saved.id);
      setDirty(false);
      onRefreshStacks();
      toast.success(
        writeToDisk && saved.file_path
          ? `Saved "${saved.name}" and synced to ${saved.file_path}`
          : `Saved stack "${saved.name}"`,
      );
      return saved;
    } catch (err) {
      toast.error(String(err));
      return null;
    } finally {
      setSaving(false);
    }
  };

  const handleCreateBlankStack = async () => {
    const idx = savedStacks.length + 1;
    const name = `stack-${idx}`;
    const toml = STARTER_TOML.replace(`name = "my-app"`, `name = "${name}"`);
    try {
      const saved = await ipc.saveStack({
        name,
        description: "Multi-tunnel stack",
        toml,
        profile: null,
      });
      setSelectedId(saved.id);
      setActiveTab("stacks");
      onRefreshStacks();
      toast.success(`Created stack "${saved.name}"`);
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleAutoDetectFolder = async () => {
    const folder = await pickFolderDialog("Choose project folder to auto-detect stack");
    if (!folder) return;
    try {
      const detected = await ipc.detectFolderStack(folder);
      const sep = isWindows ? "\\" : "/";
      const cleanBase = detected.base_dir.replace(/[\\/]+$/, "");
      const saved = await ipc.saveStack({
        name: detected.name,
        description: detected.description,
        toml: detected.toml,
        file_path: `${cleanBase}${sep}telpora.toml`,
        profile: null,
        write_to_disk: false,
      });
      setSelectedId(saved.id);
      setActiveTab("stacks");
      onRefreshStacks();
      toast.success(
        detected.detected_frameworks.length > 0
          ? `Detected ${detected.detected_frameworks.join(" + ")}`
          : `Created stack from ${detected.name}`,
      );
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleLinkFile = async () => {
    const file = await pickTomlFileDialog("Link existing telpora.toml file");
    if (!file) return;
    try {
      const linked = await ipc.linkStackFile(file);
      setSelectedId(linked.id);
      setActiveTab("stacks");
      onRefreshStacks();
      toast.success(`Linked "${linked.name}" from disk`);
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleStartStack = async (stack: SavedStack) => {
    setBusyStackId(stack.id);
    try {
      if (selectedStack?.id === stack.id && dirty) {
        const saved = await handleSaveCurrent(Boolean(stack.file_path));
        if (!saved) return;
      }
      const snap = await ipc.startSavedStack(stack.id);
      toast.success(`Stack "${snap.name}" running (${snap.public_urls.length} URL(s))`);
    } catch (err) {
      toast.error(String(err));
    } finally {
      setBusyStackId(null);
    }
  };

  const handleStopStack = async (stack: SavedStack) => {
    setBusyStackId(stack.id);
    try {
      await ipc.stopSavedStack(stack.id);
      toast.success(`Stopped stack "${stack.name}"`);
    } catch (err) {
      toast.error(String(err));
    } finally {
      setBusyStackId(null);
    }
  };

  const handleCopyEnv = async (stack: SavedStack) => {
    try {
      const resp = await ipc.getStackEnv(stack.id);
      if (!resp.running || !resp.env) {
        toast.info("Start this stack first to copy live .env URLs");
        return;
      }
      await writeClipboardText(resp.env);
      toast.success("Copied live .env exports to clipboard");
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleProbeHealth = async (stackId: string) => {
    setCheckingHealth(true);
    try {
      const res = await ipc.probeStackHealth(stackId);
      setHealth(res);
    } catch {
      setHealth([]);
    } finally {
      setCheckingHealth(false);
    }
  };

  const handleUsePreset = async (preset: StackPresetRecord) => {
    try {
      const saved = await ipc.saveStack({
        name: preset.slug,
        description: preset.description,
        toml: preset.toml,
        preset_slug: preset.slug,
        profile: null,
      });
      setSelectedId(saved.id);
      setActiveTab("stacks");
      onRefreshStacks();
      toast.success(`Created stack from preset "${preset.name}"`);
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleDeletePreset = async (preset: StackPresetRecord) => {
    try {
      await ipc.deletePreset(preset.id, preset.scope, activeSnapshot?.profile.name);
      onRefreshPresets(true);
      toast.success(`Deleted preset "${preset.slug}"`);
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleAiGenerate = async () => {
    setAiBusy(true);
    try {
      const generated = await ipc.aiGenerateStack(aiPrompt);
      handleTomlChange(generated);
      setAiOpen(false);
      toast.success("AI generated stack TOML");
    } catch (err) {
      toast.error(String(err));
    } finally {
      setAiBusy(false);
    }
  };

  const profileOptions = useMemo(
    () => [
      { value: "__active__", label: "Active Profile (Default)" },
      ...profiles.map((p) => ({
        value: p.name,
        label: `${p.name} (${p.edition})`,
      })),
    ],
    [profiles],
  );

  const runningCount = useMemo(
    () => savedStacks.filter((s) => runningByStackId.has(s.id)).length,
    [savedStacks, runningByStackId],
  );

  return (
    <div className="space-y-6">
      <PageHeader
        title="Stacks & Presets"
        description="Manage multiple project stacks simultaneously, auto-detect local repos, and share reusable presets across Desktop, CLI, and Cloud."
        actions={
          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant="outline"
              size="sm"
              onClick={() => void handleAutoDetectFolder()}
            >
              <FolderOpenIcon size={14} />
              Auto-Detect Folder
            </Button>
            <Button variant="outline" size="sm" onClick={() => void handleLinkFile()}>
              <LinkIcon size={14} />
              Link File
            </Button>
            <Button size="sm" onClick={() => void handleCreateBlankStack()}>
              <PlusIcon size={14} />
              New Stack
            </Button>
          </div>
        }
      />

      <UnderlineTabs
        value={activeTab}
        onValueChange={(v) => setActiveTab(v as "stacks" | "presets")}
        items={[
          {
            id: "stacks",
            label: (
              <span className="inline-flex items-center gap-1.5">
                <span>My Stacks</span>
                {runningCount > 0 ? <StatusDot status="active" /> : null}
              </span>
            ),
            count: savedStacks.length,
          },
          {
            id: "presets",
            label: "Preset Library",
            count: presets.length,
          },
        ]}
      />

      {activeTab === "stacks" ? (
        savedStacks.length === 0 ? (
          <EmptyState
            illustration={<FeatureIllustration name="stacks" size="lg" />}
            title="No saved stacks yet"
            description="Create a multi-tunnel stack from scratch, auto-detect a local project folder, link an existing telpora.toml, or pick a curated template."
            action={
              <div className="flex flex-wrap items-center justify-center gap-2">
                <Button size="sm" onClick={() => setActiveTab("presets")}>
                  <BookmarkSimpleIcon size={14} />
                  Browse Presets
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void handleAutoDetectFolder()}
                >
                  <FolderOpenIcon size={14} />
                  Auto-Detect Folder
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void handleCreateBlankStack()}
                >
                  <PlusIcon size={14} />
                  New Blank Stack
                </Button>
              </div>
            }
          />
        ) : (
          <div className="grid gap-5 lg:grid-cols-[288px_minmax(0,1fr)] lg:items-start">
            {/* Left Stack Rail */}
            <SectionCard flush title="Saved Stacks" className="lg:sticky lg:top-6">
              <ResourceList contained={false}>
                {savedStacks.map((stack) => {
                  const running = runningByStackId.get(stack.id);
                  const isSelected = stack.id === selectedStack?.id;
                  const isBusy = busyStackId === stack.id;
                  const serviceCount =
                    (stack.toml.match(/^\s*\[tunnels\.[A-Za-z0-9_-]+\]/gm) ?? []).length;

                  return (
                    <ResourceRow
                      key={stack.id}
                      active={isSelected}
                      onClick={() => requestSelectStack(stack.id)}
                      className="[&>div]:px-3.5 [&>div]:py-3"
                      title={
                        <span className="flex min-w-0 items-center gap-2 text-[13px] font-semibold">
                          <StatusDot status={running ? "active" : "inactive"} />
                          <span className="truncate">{stack.name}</span>
                        </span>
                      }
                      subtitle={
                        <span className="flex flex-wrap items-center gap-1.5 font-mono text-[11px]">
                          <span className="tabular-nums">
                            {serviceCount} svc{serviceCount === 1 ? "" : "s"}
                          </span>
                          <span>·</span>
                          <span>{stack.file_path ? "linked" : "saved"}</span>
                          {stack.profile ? (
                            <>
                              <span>·</span>
                              <span className="truncate">{stack.profile}</span>
                            </>
                          ) : null}
                        </span>
                      }
                      actions={
                        <Button
                          size="icon-xs"
                          variant={running ? "destructive" : "secondary"}
                          disabled={isBusy}
                          title={running ? "Stop stack" : "Start stack"}
                          onClick={() => {
                            if (running) {
                              void handleStopStack(stack);
                            } else {
                              void handleStartStack(stack);
                            }
                          }}
                        >
                          {running ? (
                            <StopIcon size={13} weight="fill" />
                          ) : (
                            <PlayIcon size={13} weight="fill" />
                          )}
                        </Button>
                      }
                    />
                  );
                })}
              </ResourceList>
            </SectionCard>

            {/* Right Studio Editor */}
            {selectedStack ? (
              <div className="min-w-0 space-y-4">
                <SectionCard
                  title={draftName || selectedStack.name}
                  description={
                    draftFilePath ? (
                      <span className="flex items-center gap-1.5 font-mono text-[11.5px]">
                        <FileCodeIcon size={13} className="shrink-0" />
                        <span className="truncate">{draftFilePath}</span>
                      </span>
                    ) : (
                      draftDescription || "Saved local stack configuration"
                    )
                  }
                  badge={
                    <div className="flex items-center gap-1.5">
                      <StatusBadge
                        status={selectedRunning ? "active" : "inactive"}
                        label={selectedRunning ? "Running" : "Stopped"}
                      />
                      {dirty ? (
                        <Badge variant="outline" className="text-[10.5px]">
                          Unsaved
                        </Badge>
                      ) : null}
                    </div>
                  }
                  actions={
                    <div className="flex flex-wrap items-center gap-1.5">
                      {selectedRunning ? (
                        <>
                          <Button
                            size="xs"
                            variant="outline"
                            onClick={() => onInspectStack(selectedRunning.scope_key)}
                          >
                            <MagnifyingGlassIcon size={13} />
                            Inspect
                          </Button>
                          <Button
                            size="xs"
                            variant="outline"
                            onClick={() => void handleCopyEnv(selectedStack)}
                          >
                            <CopyIcon size={13} />
                            Copy .env
                          </Button>
                          <Button
                            size="xs"
                            variant="destructive"
                            disabled={busyStackId === selectedStack.id}
                            onClick={() => void handleStopStack(selectedStack)}
                          >
                            <StopIcon size={13} weight="fill" />
                            Stop
                          </Button>
                        </>
                      ) : (
                        <Button
                          size="xs"
                          disabled={busyStackId === selectedStack.id}
                          onClick={() => void handleStartStack(selectedStack)}
                        >
                          <PlayIcon size={13} weight="fill" />
                          {busyStackId === selectedStack.id ? "Starting…" : "Start Stack"}
                        </Button>
                      )}

                      {dirty ? (
                        <Button
                          size="xs"
                          variant="ghost"
                          onClick={() => hydrateDraftFromStack(selectedStack)}
                        >
                          <ArrowCounterClockwiseIcon size={13} />
                          Discard
                        </Button>
                      ) : null}

                      <Button
                        size="xs"
                        variant="outline"
                        disabled={saving || !dirty}
                        onClick={() => void handleSaveCurrent(Boolean(draftFilePath))}
                      >
                        <FloppyDiskIcon size={13} />
                        {saving ? "Saving…" : "Save"}
                      </Button>

                      <Button
                        size="xs"
                        variant="ghost"
                        title="Save as reusable preset"
                        onClick={() => {
                          setEditingPreset(null);
                          setPresetSeed({
                            name: draftName,
                            description: draftDescription,
                            toml: draftToml,
                            category: "custom",
                          });
                          setPresetModalOpen(true);
                        }}
                      >
                        <BookmarkSimpleIcon size={13} />
                        Preset
                      </Button>

                      <Button
                        size="icon-xs"
                        variant="ghost"
                        title="Delete stack"
                        className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                        onClick={() => setDeleteTarget(selectedStack)}
                      >
                        <TrashIcon size={14} />
                      </Button>
                    </div>
                  }
                >
                  <div className="space-y-4">
                    {/* Live Public URLs Strip when Running */}
                    {selectedRunning && selectedRunning.public_urls.length > 0 ? (
                      <div className="space-y-2 rounded-xl bg-success-soft p-3.5">
                        <div className="flex items-center gap-2 text-xs font-semibold text-success">
                          <StatusDot status="active" pulse />
                          <span>
                            Live Public Endpoints ({selectedRunning.public_urls.length})
                          </span>
                        </div>
                        <div className="flex flex-wrap gap-2">
                          {selectedRunning.public_urls.map((url) => (
                            <div
                              key={url}
                              className="inline-flex items-center gap-1.5 rounded-lg bg-card px-2.5 py-1 font-mono text-[11px] text-text-heading"
                            >
                              <span className="truncate">{url}</span>
                              <CopyButton value={url} size="icon-xs" />
                              {url.startsWith("http") ? (
                                <button
                                  type="button"
                                  title="Open in browser"
                                  onClick={() => void openExternalUrl(url)}
                                  className="text-text-muted transition-colors hover:text-foreground"
                                >
                                  <ArrowSquareOutIcon size={13} />
                                </button>
                              ) : null}
                            </div>
                          ))}
                        </div>
                      </div>
                    ) : null}

                    {/* Collapsible Stack Metadata & Profile */}
                    <Disclosure summary="Stack metadata & pinned profile">
                      <div className="grid gap-3 pt-1 sm:grid-cols-3">
                        <TextInput
                          label="Stack Name"
                          value={draftName}
                          onChange={(v) => {
                            setDraftName(v);
                            setDirty(true);
                          }}
                          placeholder="my-app"
                        />
                        <TextInput
                          label="Description"
                          optional
                          value={draftDescription}
                          onChange={(v) => {
                            setDraftDescription(v);
                            setDirty(true);
                          }}
                          placeholder="Local web + API + DB"
                        />
                        <SelectInput
                          label="Pinned Profile"
                          value={draftProfile}
                          onChange={(v) => {
                            setDraftProfile(v);
                            setDirty(true);
                          }}
                          options={profileOptions}
                        />
                      </div>
                    </Disclosure>
                  </div>
                </SectionCard>

                {/* Editor Mode Bar + Health Check + AI Copilot */}
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <SegmentedControl<"visual" | "toml">
                    size="sm"
                    ariaLabel="Stack editor mode"
                    value={editorMode}
                    onValueChange={setEditorMode}
                    options={[
                      { value: "visual", label: "Visual Services", icon: <SquaresFourIcon /> },
                      { value: "toml", label: "TOML Code", icon: <CodeIcon /> },
                    ]}
                  />

                  <div className="flex items-center gap-2">
                    <Button
                      size="xs"
                      variant="outline"
                      disabled={checkingHealth}
                      onClick={() => void handleProbeHealth(selectedStack.id)}
                    >
                      <HeartbeatIcon
                        size={14}
                        className={checkingHealth ? "animate-pulse" : undefined}
                      />
                      Check Local Ports
                    </Button>
                    {aiConfig?.enabled ? (
                      <Button size="xs" variant="outline" onClick={() => setAiOpen(true)}>
                        <SparkleIcon size={14} weight="duotone" />
                        Generate with AI
                      </Button>
                    ) : null}
                  </div>
                </div>

                {editorMode === "visual" && parsed ? (
                  <StackVisualEditor
                    config={parsed}
                    health={health}
                    onChange={(next) => void handleVisualChange(next)}
                  />
                ) : (
                  <SectionCard
                    title="telpora.toml"
                    badge={(() => {
                      const errs = tomlDiagnostics.filter((d) => d.severity === "error").length;
                      const warns = tomlDiagnostics.filter((d) => d.severity === "warning").length;
                      if (errs > 0) {
                        return (
                          <Badge variant="destructive" className="font-mono text-[10.5px]">
                            {errs} {errs === 1 ? "error" : "errors"}
                          </Badge>
                        );
                      }
                      if (warns > 0) {
                        return (
                          <Badge variant="outline" className="font-mono text-[10.5px] text-warning">
                            {warns} {warns === 1 ? "warning" : "warnings"}
                          </Badge>
                        );
                      }
                      return (
                        <Badge variant="secondary" className="font-mono text-[10.5px] text-success">
                          Valid
                        </Badge>
                      );
                    })()}
                  >
                    <CodeInput
                      language="toml"
                      value={draftToml}
                      onChange={handleTomlChange}
                      tomlSchema={STACK_TOML_SCHEMA}
                      onLint={lintStackToml}
                      onDiagnosticsChange={handleDiagnosticsChange}
                      rows={15}
                      minHeight="300px"
                      maxHeight="520px"
                    />
                  </SectionCard>
                )}
              </div>
            ) : null}
          </div>
        )
      ) : (
        <PresetLibrary
          presets={presets}
          refreshing={refreshingPresets}
          onRefresh={() => {
            setRefreshingPresets(true);
            onRefreshPresets(true);
            setTimeout(() => setRefreshingPresets(false), 500);
          }}
          onUsePreset={(preset) => void handleUsePreset(preset)}
          onCreatePreset={() => {
            setEditingPreset(null);
            setPresetSeed(null);
            setPresetModalOpen(true);
          }}
          onDuplicatePreset={(preset) => {
            setEditingPreset(null);
            setPresetSeed({
              slug: `${preset.slug}-custom`,
              name: `${preset.name} (Copy)`,
              description: preset.description,
              category: preset.category,
              tags: preset.tags,
              toml: preset.toml,
            });
            setPresetModalOpen(true);
          }}
          onEditPreset={(preset) => {
            setEditingPreset(preset);
            setPresetSeed(null);
            setPresetModalOpen(true);
          }}
          onDeletePreset={(preset) => void handleDeletePreset(preset)}
        />
      )}

      <SavePresetModal
        open={presetModalOpen}
        onOpenChange={setPresetModalOpen}
        isCloudProfile={isCloudProfile}
        activeProfileName={activeSnapshot?.profile.name}
        editing={editingPreset}
        initialDraft={presetSeed}
        onSaved={() => onRefreshPresets(true)}
      />

      {/* Unsaved draft switch guard */}
      <ConfirmDialog
        open={pendingSelectId !== null}
        onOpenChange={(open) => {
          if (!open) setPendingSelectId(null);
        }}
        title="Discard unsaved stack changes?"
        description="You have unsaved edits in the current stack. Switching stacks will discard those edits."
        confirmLabel="Discard & Switch"
        variant="destructive"
        onConfirm={() => {
          const next = pendingSelectId;
          setPendingSelectId(null);
          setDirty(false);
          if (next) setSelectedId(next);
        }}
      />

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
        title="Delete saved stack?"
        description={
          deleteTarget
            ? `"${deleteTarget.name}" will be removed from Telpora${deleteTarget.file_path ? " (your telpora.toml file on disk will not be deleted)" : ""}. Running tunnels for this stack will be stopped.`
            : ""
        }
        confirmLabel="Delete Stack"
        variant="destructive"
        onConfirm={() => {
          if (!deleteTarget) return;
          const id = deleteTarget.id;
          setDeleteTarget(null);
          void ipc
            .deleteSavedStack(id)
            .then(() => {
              onRefreshStacks();
              toast.success("Stack removed");
            })
            .catch((e) => toast.error(String(e)));
        }}
      />

      <Modal
        open={aiOpen}
        onOpenChange={setAiOpen}
        title="Generate telpora.toml with AI"
        description="Uses your configured AI provider to draft a multi-tunnel stack."
        footer={
          <div className="flex w-full justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setAiOpen(false)}>
              Cancel
            </Button>
            <Button size="sm" disabled={aiBusy} onClick={() => void handleAiGenerate()}>
              {aiBusy ? <ArrowsClockwiseIcon size={14} className="animate-spin" /> : null}
              {aiBusy ? "Generating…" : "Generate TOML"}
            </Button>
          </div>
        }
      >
        <TextInput
          label="What should this stack expose?"
          value={aiPrompt}
          onChange={setAiPrompt}
          placeholder="Next.js on 3000 with CORS + Laravel API on 8000"
        />
      </Modal>
    </div>
  );
}
