import { useCallback, useEffect, useMemo, useState } from "react";
import {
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
  StackIcon,
  StopIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type {
  AiCopilotConfig,
  ManagedTunnel,
  ProfileRecord,
  ProfileSnapshot,
  ProjectConfig,
  SavedStack,
  StackPresetRecord,
  TargetHealth,
} from "@telpora/shared";
import {
  AlertBanner,
  Badge,
  Button,
  Card,
  CardContent,
  CodeInput,
  ConfirmDialog,
  EmptyState,
  Modal,
  PageHeader,
  SelectInput,
  StatusBadge,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  TextInput,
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
  const [activeTab, setActiveTab] = useState("stacks");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [editorMode, setEditorMode] = useState<"visual" | "toml">("visual");

  // Working editor buffer for the currently selected (or draft) stack
  const [draftName, setDraftName] = useState("my-app");
  const [draftDescription, setDraftDescription] = useState("");
  const [draftProfile, setDraftProfile] = useState<string>("__active__");
  const [draftFilePath, setDraftFilePath] = useState<string | null>(null);
  const [draftPresetSlug, setDraftPresetSlug] = useState<string | null>(null);
  const [draftToml, setDraftToml] = useState(STARTER_TOML);
  const [parsed, setParsed] = useState<ProjectConfig | null>(null);
  const [parseError, setParseError] = useState<string | null>(null);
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
    } else if (selectedId && savedStacks.length > 0 && !savedStacks.some((s) => s.id === selectedId)) {
      setSelectedId(savedStacks[0].id);
    }
  }, [savedStacks, selectedId]);

  const validateToml = useCallback(async (src: string) => {
    try {
      const cfg = await ipc.parseStackToml(src);
      setParsed(cfg);
      setParseError(null);
      return cfg;
    } catch (err) {
      setParsed(null);
      setParseError((err as Error).message || String(err));
      return null;
    }
  }, []);

  // Load selected stack into editor buffer
  useEffect(() => {
    if (!selectedStack) {
      void validateToml(draftToml);
      setHealth([]);
      return;
    }
    setDraftName(selectedStack.name);
    setDraftDescription(selectedStack.description);
    setDraftProfile(selectedStack.profile ?? "__active__");
    setDraftFilePath(selectedStack.file_path ?? null);
    setDraftPresetSlug(selectedStack.preset_slug ?? null);
    setDraftToml(selectedStack.toml);
    setDirty(false);
    void validateToml(selectedStack.toml);
    setCheckingHealth(true);
    void ipc
      .probeStackHealth(selectedStack.id)
      .then(setHealth)
      .catch(() => setHealth([]))
      .finally(() => setCheckingHealth(false));
  }, [selectedStack?.id, selectedStack?.updated_at_ms]);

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
    setParseError(null);
    setDirty(true);
    try {
      const formatted = await ipc.formatStackToml(nextCfg);
      setDraftToml(formatted);
    } catch {
      // Ignore transient format error
    }
  };

  const handleTomlChange = (nextRaw: string) => {
    setDraftToml(nextRaw);
    setDirty(true);
    void validateToml(nextRaw);
  };

  const handleSaveCurrent = async (writeToDisk = false): Promise<SavedStack | null> => {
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
    <div className="space-y-5">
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
              <FolderOpenIcon className="size-3.5" />
              Auto-Detect Folder
            </Button>
            <Button variant="outline" size="sm" onClick={() => void handleLinkFile()}>
              <LinkIcon className="size-3.5" />
              Link File
            </Button>
            <Button size="sm" onClick={() => void handleCreateBlankStack()}>
              <PlusIcon className="size-3.5" />
              New Stack
            </Button>
          </div>
        }
      />

      <Tabs value={activeTab} onValueChange={setActiveTab} className="space-y-4">
        <TabsList>
          <TabsTrigger value="stacks">
            My Stacks
            <span className="rounded-full bg-foreground/[0.08] px-1.5 py-0.5 font-mono text-[10px] tabular-nums">
              {savedStacks.length}
            </span>
            {runningCount > 0 && (
              <span className="inline-flex size-1.5 rounded-full bg-emerald-500" />
            )}
          </TabsTrigger>
          <TabsTrigger value="presets">
            Preset Library
            <span className="rounded-full bg-foreground/[0.08] px-1.5 py-0.5 font-mono text-[10px] tabular-nums">
              {presets.length}
            </span>
          </TabsTrigger>
        </TabsList>

        {/* Tab 1: Multi-Stack Master-Detail Studio */}
        <TabsContent value="stacks">
          {savedStacks.length === 0 ? (
            <EmptyState
              icon={<StackIcon className="size-6" />}
              title="No saved stacks yet"
              description="Create a multi-tunnel stack from scratch, auto-detect a local project folder, link an existing telpora.toml, or pick a curated template from the Preset Library."
              action={
                <div className="flex flex-wrap items-center justify-center gap-2">
                  <Button size="sm" onClick={() => setActiveTab("presets")}>
                    <BookmarkSimpleIcon className="size-4" />
                    Browse Presets
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() => void handleAutoDetectFolder()}
                  >
                    <FolderOpenIcon className="size-4" />
                    Auto-Detect Folder
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() => void handleCreateBlankStack()}
                  >
                    <PlusIcon className="size-4" />
                    New Blank Stack
                  </Button>
                </div>
              }
            />
          ) : (
            <div className="grid gap-4 lg:grid-cols-[276px_minmax(0,1fr)]">
              {/* Left Stack Rail */}
              <div className="space-y-2">
                {savedStacks.map((stack) => {
                  const running = runningByStackId.get(stack.id);
                  const isSelected = stack.id === selectedStack?.id;
                  const isBusy = busyStackId === stack.id;
                  const serviceCount =
                    (stack.toml.match(/^\s*\[tunnels\.[A-Za-z0-9_-]+\]/gm) ?? []).length;

                  return (
                    <div
                      key={stack.id}
                      role="button"
                      tabIndex={0}
                      onClick={() => setSelectedId(stack.id)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          setSelectedId(stack.id);
                        }
                      }}
                      className={
                        isSelected
                          ? "group flex cursor-pointer items-center justify-between gap-2 rounded-2xl border border-brand-accent/60 bg-card px-3.5 py-3 shadow-xs transition-colors"
                          : "group flex cursor-pointer items-center justify-between gap-2 rounded-2xl border border-border/60 bg-card/60 px-3.5 py-3 transition-colors hover:border-border hover:bg-card"
                      }
                    >
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex items-center gap-2">
                          <span
                            className={
                              running
                                ? "size-2 shrink-0 rounded-full bg-emerald-500"
                                : "size-2 shrink-0 rounded-full bg-muted-foreground/30"
                            }
                          />
                          <span className="truncate text-[13px] font-semibold text-foreground">
                            {stack.name}
                          </span>
                        </div>
                        <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-muted-foreground">
                          <span className="font-mono tabular-nums">
                            {serviceCount} svc{serviceCount === 1 ? "" : "s"}
                          </span>
                          <span>·</span>
                          <span className="truncate">
                            {stack.file_path ? "linked" : "saved"}
                          </span>
                          {stack.profile && (
                            <>
                              <span>·</span>
                              <span className="truncate font-mono">{stack.profile}</span>
                            </>
                          )}
                        </div>
                      </div>

                      <Button
                        size="icon-xs"
                        variant={running ? "destructive" : "secondary"}
                        disabled={isBusy}
                        title={running ? "Stop stack" : "Start stack"}
                        onClick={(e) => {
                          e.stopPropagation();
                          if (running) {
                            void handleStopStack(stack);
                          } else {
                            void handleStartStack(stack);
                          }
                        }}
                      >
                        {running ? (
                          <StopIcon className="size-3.5" weight="fill" />
                        ) : (
                          <PlayIcon className="size-3.5" weight="fill" />
                        )}
                      </Button>
                    </div>
                  );
                })}
              </div>

              {/* Right Studio Editor */}
              {selectedStack && (
                <div className="min-w-0 space-y-4">
                  {/* Stack Header & Controls */}
                  <Card className="border-border/60 bg-card shadow-none">
                    <CardContent className="space-y-4 p-4">
                      <div className="flex flex-wrap items-start justify-between gap-3">
                        <div className="min-w-0 space-y-1">
                          <div className="flex flex-wrap items-center gap-2">
                            <h2 className="truncate text-base font-semibold tracking-tight text-foreground">
                              {draftName || selectedStack.name}
                            </h2>
                            <StatusBadge
                              status={selectedRunning ? "active" : "inactive"}
                              label={selectedRunning ? "Running" : "Stopped"}
                            />
                            {dirty && (
                              <Badge variant="outline" className="text-[10px]">
                                Unsaved changes
                              </Badge>
                            )}
                          </div>
                          {draftFilePath && (
                            <p className="flex items-center gap-1.5 truncate font-mono text-[11px] text-muted-foreground">
                              <FileCodeIcon className="size-3.5 shrink-0" />
                              {draftFilePath}
                            </p>
                          )}
                        </div>

                        <div className="flex flex-wrap items-center gap-1.5">
                          {selectedRunning ? (
                            <>
                              <Button
                                size="xs"
                                variant="outline"
                                onClick={() => onInspectStack(selectedRunning.scope_key)}
                              >
                                <MagnifyingGlassIcon className="size-3.5" />
                                Inspect Stack
                              </Button>
                              <Button
                                size="xs"
                                variant="outline"
                                onClick={() => void handleCopyEnv(selectedStack)}
                              >
                                <CopyIcon className="size-3.5" />
                                Copy .env
                              </Button>
                              <Button
                                size="xs"
                                variant="destructive"
                                disabled={busyStackId === selectedStack.id}
                                onClick={() => void handleStopStack(selectedStack)}
                              >
                                <StopIcon className="size-3.5" weight="fill" />
                                Stop
                              </Button>
                            </>
                          ) : (
                            <Button
                              size="xs"
                              disabled={busyStackId === selectedStack.id}
                              onClick={() => void handleStartStack(selectedStack)}
                            >
                              <PlayIcon className="size-3.5" weight="fill" />
                              {busyStackId === selectedStack.id ? "Starting…" : "Start Stack"}
                            </Button>
                          )}

                          <Button
                            size="xs"
                            variant="outline"
                            disabled={saving || !dirty}
                            onClick={() => void handleSaveCurrent(Boolean(draftFilePath))}
                          >
                            <FloppyDiskIcon className="size-3.5" />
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
                            <BookmarkSimpleIcon className="size-3.5" />
                            Save as Preset
                          </Button>

                          <Button
                            size="icon-xs"
                            variant="ghost"
                            title="Delete stack"
                            onClick={() => setDeleteTarget(selectedStack)}
                          >
                            <TrashIcon className="size-3.5 text-destructive" />
                          </Button>
                        </div>
                      </div>

                      {/* Live Public URLs Strip when Running */}
                      {selectedRunning && selectedRunning.public_urls.length > 0 && (
                        <div className="space-y-1.5 rounded-xl border border-emerald-500/25 bg-emerald-500/[0.06] p-3">
                          <p className="text-[11px] font-medium text-emerald-500">
                            Live Public Endpoints ({selectedRunning.public_urls.length})
                          </p>
                          <div className="flex flex-wrap gap-2">
                            {selectedRunning.public_urls.map((url) => (
                              <div
                                key={url}
                                className="inline-flex items-center gap-1.5 rounded-lg border border-border/60 bg-background/80 px-2.5 py-1 font-mono text-[11px]"
                              >
                                <span className="truncate">{url}</span>
                                <button
                                  type="button"
                                  title="Copy URL"
                                  onClick={() => {
                                    void writeClipboardText(url)
                                      .then(() => toast.success("Copied URL"))
                                      .catch((err) => toast.error(String(err)));
                                  }}
                                  className="text-muted-foreground hover:text-foreground"
                                >
                                  <CopyIcon className="size-3" />
                                </button>
                                {url.startsWith("http") && (
                                  <button
                                    type="button"
                                    title="Open in browser"
                                    onClick={() => void openExternalUrl(url)}
                                    className="text-muted-foreground hover:text-foreground"
                                  >
                                    <ArrowSquareOutIcon className="size-3" />
                                  </button>
                                )}
                              </div>
                            ))}
                          </div>
                        </div>
                      )}

                      {/* Stack Metadata Row */}
                      <div className="grid gap-3 sm:grid-cols-3">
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
                    </CardContent>
                  </Card>

                  {/* Editor Mode Bar + Health Check + AI Copilot */}
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="inline-flex items-center rounded-full border border-border/60 bg-muted/70 p-0.5">
                      <button
                        type="button"
                        onClick={() => setEditorMode("visual")}
                        className={
                          editorMode === "visual"
                            ? "inline-flex items-center gap-1.5 rounded-full bg-card px-3 py-1 text-xs font-medium text-foreground shadow-xs"
                            : "inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-xs font-medium text-muted-foreground hover:text-foreground"
                        }
                      >
                        <SquaresFourIcon className="size-3.5" />
                        Visual Services
                      </button>
                      <button
                        type="button"
                        onClick={() => setEditorMode("toml")}
                        className={
                          editorMode === "toml"
                            ? "inline-flex items-center gap-1.5 rounded-full bg-card px-3 py-1 text-xs font-medium text-foreground shadow-xs"
                            : "inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-xs font-medium text-muted-foreground hover:text-foreground"
                        }
                      >
                        <CodeIcon className="size-3.5" />
                        TOML Code
                      </button>
                    </div>

                    <div className="flex items-center gap-2">
                      <Button
                        size="xs"
                        variant="outline"
                        disabled={checkingHealth}
                        onClick={() => void handleProbeHealth(selectedStack.id)}
                      >
                        <HeartbeatIcon
                          className={checkingHealth ? "size-3.5 animate-pulse" : "size-3.5"}
                        />
                        Check Local Ports
                      </Button>
                      {aiConfig?.enabled && (
                        <Button size="xs" variant="outline" onClick={() => setAiOpen(true)}>
                          <SparkleIcon className="size-3.5" />
                          Generate with AI
                        </Button>
                      )}
                    </div>
                  </div>

                  {parseError && <AlertBanner variant="destructive" title={parseError} />}

                  {editorMode === "visual" && parsed ? (
                    <StackVisualEditor
                      config={parsed}
                      health={health}
                      onChange={(next) => void handleVisualChange(next)}
                    />
                  ) : (
                    <CodeInput
                      label="telpora.toml"
                      language="toml"
                      value={draftToml}
                      onChange={handleTomlChange}
                      rows={15}
                      minHeight="300px"
                      maxHeight="520px"
                    />
                  )}
                </div>
              )}
            </div>
          )}
        </TabsContent>

        {/* Tab 2: 3-Tier Preset Library */}
        <TabsContent value="presets">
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
        </TabsContent>
      </Tabs>

      <SavePresetModal
        open={presetModalOpen}
        onOpenChange={setPresetModalOpen}
        isCloudProfile={isCloudProfile}
        activeProfileName={activeSnapshot?.profile.name}
        editing={editingPreset}
        initialDraft={presetSeed}
        onSaved={() => onRefreshPresets(true)}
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
        description="Uses your configured BYOK AI provider to draft a multi-tunnel stack."
      >
        <div className="space-y-4">
          <TextInput
            label="What should this stack expose?"
            value={aiPrompt}
            onChange={setAiPrompt}
            placeholder="Next.js on 3000 with CORS + Laravel API on 8000"
          />
          <div className="flex justify-end gap-2">
            <Button variant="outline" onClick={() => setAiOpen(false)}>
              Cancel
            </Button>
            <Button disabled={aiBusy} onClick={() => void handleAiGenerate()}>
              <ArrowsClockwiseIcon
                className={aiBusy ? "size-4 animate-spin" : "hidden"}
              />
              {aiBusy ? "Generating…" : "Generate TOML"}
            </Button>
          </div>
        </div>
      </Modal>
    </div>
  );
}
