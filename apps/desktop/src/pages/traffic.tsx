import { useEffect, useState } from "react";
import {
  ArrowCounterClockwiseIcon,
  CopySimpleIcon,
  PauseCircleIcon,
  PencilSimpleIcon,
  PlusIcon,
  ShieldIcon,
  TrashIcon,
  WarningIcon,
  WaveformIcon,
} from "@phosphor-icons/react";
import type {
  AiCopilotConfig,
  BreakpointRule,
  CapturedExchange,
  ManagedTunnel,
  MockRule,
  PausedRequest,
  TrafficStats,
} from "@telpora/shared";
import {
  AlertBanner,
  Badge,
  Button,
  CodeInput,
  MethodBadge,
  Modal,
  NumberInput,
  ResourceList,
  ResourceRow,
  SectionCard,
  SelectInput,
  Switch,
  TextInput,
  UnderlineTabs,
  cn,
  toast,
} from "@telpora/ui";
import { BreakpointRuleSheet } from "../components/traffic/breakpoint-rule-sheet";
import { PausedWorkbench } from "../components/traffic/paused-workbench";
import { formatDuration } from "../lib/format";
import { ipc, type DesktopPrefs } from "../lib/ipc";
import { InspectorPage } from "./inspector";

export interface TrafficPageProps {
  entries: CapturedExchange[];
  tunnels: ManagedTunnel[];
  stats: TrafficStats | null;
  pausedScopes: string[];
  breakpoints: BreakpointRule[];
  pausedRequests: PausedRequest[];
  mocks: MockRule[];
  aiConfig: AiCopilotConfig | null;
  prefs?: DesktopPrefs | null;
  onPrefsChanged?: (next: DesktopPrefs) => void;
  initialTab?: "stream" | "paused" | "rules";
  initialScopeFilter?: string | null;
  initialEntryId?: string | null;
  onSelectTunnel: (tunnelId: string) => void;
  onRefresh: () => void;
  onRefreshRules: () => void;
  onSaveGeneratedDecoder?: (toml: string) => void;
}

type TrafficTab = "stream" | "paused" | "rules";

const HTTP_METHOD_OPTIONS = [
  { value: "", label: "Any Method" },
  { value: "GET", label: "GET" },
  { value: "POST", label: "POST" },
  { value: "PUT", label: "PUT" },
  { value: "PATCH", label: "PATCH" },
  { value: "DELETE", label: "DELETE" },
  { value: "OPTIONS", label: "OPTIONS" },
];

function phaseShortLabel(phase?: BreakpointRule["phase"]): string {
  if (phase === "response") return "RES";
  if (phase === "both") return "REQ+RES";
  if (phase === "websocket") return "WS";
  return "REQ";
}

export function TrafficPage({
  entries,
  tunnels,
  stats,
  pausedScopes,
  breakpoints,
  pausedRequests,
  mocks,
  aiConfig,
  prefs,
  onPrefsChanged,
  initialTab = "stream",
  initialScopeFilter,
  initialEntryId,
  onSelectTunnel,
  onRefresh,
  onRefreshRules,
  onSaveGeneratedDecoder,
}: TrafficPageProps) {
  const [tab, setTab] = useState<TrafficTab>(initialTab);
  const [globalEnabled, setGlobalEnabled] = useState<boolean>(
    stats?.breakpoints_global_enabled ?? true,
  );

  // Breakpoint Rule Sheet (create & edit)
  const [bpSheetOpen, setBpSheetOpen] = useState(false);
  const [editingBpRule, setEditingBpRule] = useState<BreakpointRule | null>(null);

  // Mock modal (create & edit)
  const [mockModal, setMockModal] = useState(false);
  const [editingMockId, setEditingMockId] = useState<string | null>(null);
  const [mockMethod, setMockMethod] = useState("GET");
  const [mockPath, setMockPath] = useState("/api/mock");
  const [mockStatus, setMockStatus] = useState<number | "">(200);
  const [mockDelayMs, setMockDelayMs] = useState<number | "">(0);
  const [mockBody, setMockBody] = useState('{\n  "ok": true\n}');

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab]);

  useEffect(() => {
    if (typeof stats?.breakpoints_global_enabled === "boolean") {
      setGlobalEnabled(stats.breakpoints_global_enabled);
    }
  }, [stats?.breakpoints_global_enabled]);

  const handleToggleGlobalBreakpoints = async (enabled: boolean) => {
    setGlobalEnabled(enabled);
    try {
      await ipc.setBreakpointsGlobalStatus(enabled);
      onRefreshRules();
      toast.success(enabled ? "Breakpoints active" : "All breakpoints muted");
    } catch (err) {
      setGlobalEnabled(!enabled);
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  const handleToggleAutoFocus = async (checked: boolean) => {
    if (!prefs) return;
    try {
      const saved = await ipc.saveDesktopPrefs({ ...prefs, auto_focus_breakpoints: checked });
      onPrefsChanged?.(saved);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  const openNewBreakpoint = () => {
    setEditingBpRule(null);
    setBpSheetOpen(true);
  };

  const openEditBreakpoint = (rule: BreakpointRule) => {
    setEditingBpRule(rule);
    setBpSheetOpen(true);
  };

  const handleDuplicateBreakpoint = async (rule: BreakpointRule) => {
    try {
      await ipc.upsertBreakpointRule({
        ...rule,
        id: "",
        name: `${rule.name} (copy)`,
        hit_count: 0,
      });
      onRefreshRules();
      toast.success("Breakpoint duplicated");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  const openNewMock = () => {
    setEditingMockId(null);
    setMockMethod("GET");
    setMockPath("/api/mock");
    setMockStatus(200);
    setMockDelayMs(0);
    setMockBody('{\n  "ok": true\n}');
    setMockModal(true);
  };

  const openEditMock = (rule: MockRule) => {
    setEditingMockId(rule.id);
    setMockMethod(rule.method ?? "");
    setMockPath(rule.path_pattern);
    setMockStatus(rule.status);
    setMockDelayMs(rule.delay_ms);
    setMockBody(rule.body);
    setMockModal(true);
  };

  const handleSaveMock = async () => {
    try {
      const id = editingMockId ?? crypto.randomUUID();
      const existing = editingMockId ? mocks.find((m) => m.id === editingMockId) : null;
      const pattern = mockPath.trim() || "*";
      await ipc.upsertMockRule({
        id,
        name: `${mockMethod || "ANY"} ${pattern}`,
        enabled: existing ? existing.enabled : true,
        scope_key: existing?.scope_key ?? null,
        method: mockMethod ? mockMethod.toUpperCase() : null,
        path_pattern: pattern,
        status: typeof mockStatus === "number" ? mockStatus : 200,
        headers: existing?.headers ?? [["content-type", "application/json"]],
        body: mockBody,
        delay_ms: typeof mockDelayMs === "number" ? mockDelayMs : 0,
      });
      setMockModal(false);
      onRefreshRules();
      toast.success(editingMockId ? "Mock rule updated" : "Mock rule added");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  const handleSavePausedAsMock = async (mock: MockRule) => {
    try {
      await ipc.upsertMockRule(mock);
      onRefreshRules();
      toast.success(`Saved local mock for ${mock.path_pattern}`);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  const resolveScopeDisplay = (scopeKey?: string | null) => {
    if (!scopeKey) return "All tunnels";
    const t = tunnels.find((tun) => tun.scope_key === scopeKey);
    return t ? t.name || t.public_urls[0]?.replace(/^https?:\/\//, "") || t.local_target : "Specific tunnel";
  };

  const hasShadowingMock = (rule: BreakpointRule) => {
    if (rule.phase === "websocket") return false;
    return mocks.some(
      (m) =>
        m.enabled &&
        m.path_pattern === rule.path_pattern &&
        (!m.method || !rule.method || m.method.toUpperCase() === rule.method.toUpperCase()),
    );
  };

  const errCount = (stats?.errors_4xx ?? 0) + (stats?.errors_5xx ?? 0);
  const streamCount = (stats?.ws_entries ?? 0) + (stats?.sse_entries ?? 0);

  return (
    <div className="telpora-view-enter flex min-h-0 flex-1 flex-col overflow-hidden">
      {/* Unified Top Bar: UnderlineTabs + Live Telemetry Strip */}
      <div className="shrink-0 px-5 pt-3">
        <UnderlineTabs
          value={tab}
          onValueChange={(v) => setTab(v as TrafficTab)}
          items={[
            {
              id: "stream",
              label: "Live Stream",
              icon: <WaveformIcon weight={tab === "stream" ? "duotone" : "regular"} />,
              count: entries.length,
            },
            {
              id: "paused",
              label: "Paused",
              icon: <PauseCircleIcon weight={tab === "paused" ? "duotone" : "regular"} />,
              count: pausedRequests.length > 0 ? pausedRequests.length : undefined,
            },
            {
              id: "rules",
              label: "Rules",
              icon: <ShieldIcon weight={tab === "rules" ? "duotone" : "regular"} />,
              count: breakpoints.length + mocks.length,
            },
          ]}
          trailing={
            tab === "rules" ? (
              <div className="flex items-center gap-1.5">
                <Button size="xs" variant="outline" onClick={openNewBreakpoint}>
                  <PlusIcon size={13} />
                  Breakpoint
                </Button>
                <Button size="xs" variant="outline" onClick={openNewMock}>
                  <PlusIcon size={13} />
                  Local Mock
                </Button>
              </div>
            ) : stats ? (
              <div className="flex items-center gap-3 font-mono text-[11px] text-text-secondary tabular-nums">
                <span>
                  <strong className="font-semibold text-text-heading">{stats.total_entries}</strong>{" "}
                  reqs
                </span>
                <span className={errCount > 0 ? "text-warning" : undefined}>
                  {stats.errors_4xx} 4xx ·{" "}
                  <span className={stats.errors_5xx > 0 ? "text-destructive" : undefined}>
                    {stats.errors_5xx} 5xx
                  </span>
                </span>
                {streamCount > 0 ? (
                  <span className="text-info">
                    {stats.ws_entries} WS · {stats.sse_entries} SSE
                  </span>
                ) : null}
                <span>avg {formatDuration(stats.avg_duration_ms)}</span>
              </div>
            ) : undefined
          }
        />
      </div>

      {/* Body */}
      {tab === "stream" ? (
        <div className="flex min-h-0 flex-1 flex-col overflow-hidden px-5 py-4">
          <InspectorPage
            entries={entries}
            tunnels={tunnels}
            stats={stats}
            pausedScopes={pausedScopes}
            aiConfig={aiConfig}
            embedded
            initialScopeFilter={initialScopeFilter}
            initialEntryId={initialEntryId}
            onOpenTunnelDetail={onSelectTunnel}
            onRefresh={onRefresh}
            onRefreshRules={onRefreshRules}
            onSaveGeneratedDecoder={onSaveGeneratedDecoder}
          />
        </div>
      ) : tab === "paused" ? (
        <PausedWorkbench
          pausedRequests={pausedRequests}
          tunnels={tunnels}
          autoFocus={Boolean(prefs?.auto_focus_breakpoints)}
          onToggleAutoFocus={(next) => void handleToggleAutoFocus(next)}
          onResolved={onRefreshRules}
          onOpenRules={() => setTab("rules")}
          onSaveAsMock={handleSavePausedAsMock}
        />
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto p-6">
          <div className="mx-auto max-w-[940px] space-y-6">
            {!globalEnabled ? (
              <AlertBanner
                variant="warning"
                title="All breakpoints are temporarily muted"
                description="Live traffic passes through without pausing while your individual rules stay saved."
                action={
                  <Button
                    size="xs"
                    variant="outline"
                    onClick={() => void handleToggleGlobalBreakpoints(true)}
                  >
                    Resume Breakpoints
                  </Button>
                }
              />
            ) : null}

            {/* Breakpoints */}
            <SectionCard
              flush
              title="Breakpoints"
              description="Pause matching HTTP requests, HTTP responses, or WebSocket frames mid-flight."
              badge={
                breakpoints.length > 0 ? (
                  <Badge variant="secondary" className="font-mono tabular-nums">
                    {breakpoints.length}
                  </Badge>
                ) : undefined
              }
              actions={
                <div className="flex items-center gap-3">
                  <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-text-secondary">
                    <Switch
                      size="sm"
                      checked={globalEnabled}
                      onCheckedChange={(checked) => void handleToggleGlobalBreakpoints(checked)}
                      aria-label="Enable all breakpoints"
                    />
                    <span>{globalEnabled ? "Active" : "Muted"}</span>
                  </label>
                  <Button size="xs" variant="outline" onClick={openNewBreakpoint}>
                    <PlusIcon size={13} />
                    Add Breakpoint
                  </Button>
                </div>
              }
            >
              {breakpoints.length === 0 ? (
                <div className="px-5 py-8 text-center text-xs text-text-secondary">
                  No breakpoint rules configured. Add a rule or click Break on any captured request.
                </div>
              ) : (
                <ResourceList contained={false}>
                  {breakpoints.map((rule) => {
                    const phase = rule.phase ?? "request";
                    const condCount = rule.conditions?.length ?? 0;
                    const hits = rule.hit_count ?? 0;
                    const exhausted = Boolean(rule.max_hits && hits >= rule.max_hits);
                    const shadowed = hasShadowingMock(rule);
                    return (
                      <ResourceRow
                        key={rule.id}
                        onClick={() => openEditBreakpoint(rule)}
                        title={
                          <span className="flex flex-wrap items-center gap-2 font-mono text-xs">
                            <Badge
                              variant="secondary"
                              className={cn(
                                "px-1.5 py-0 text-[10px]",
                                phase === "response"
                                  ? "text-info"
                                  : phase === "request"
                                    ? "text-warning"
                                    : undefined,
                              )}
                            >
                              {phaseShortLabel(phase)}
                            </Badge>
                            {phase !== "websocket" ? (
                              <MethodBadge method={rule.method ?? "ANY"} />
                            ) : null}
                            <span className="truncate font-medium text-text-heading">
                              {rule.path_pattern}
                            </span>
                            {rule.path_match_mode && rule.path_match_mode !== "glob" ? (
                              <Badge variant="outline" className="text-[10px]">
                                {rule.path_match_mode}
                              </Badge>
                            ) : null}
                            {rule.max_hits === 1 ? (
                              <Badge variant="outline" className="text-[10px]">
                                one-shot
                              </Badge>
                            ) : null}
                            {shadowed ? (
                              <span
                                title="An enabled Local Mock matches this same route and runs before breakpoints."
                                className="inline-flex items-center gap-1 text-[10.5px] font-sans text-warning"
                              >
                                <WarningIcon size={12} weight="fill" />
                                shadowed by mock
                              </span>
                            ) : null}
                          </span>
                        }
                        subtitle={
                          <span className="flex flex-wrap items-center gap-1.5 text-[11px] text-text-secondary">
                            <span>{resolveScopeDisplay(rule.scope_key)}</span>
                            {condCount > 0 ? (
                              <>
                                <span>·</span>
                                <span>
                                  {condCount} condition{condCount === 1 ? "" : "s"}
                                </span>
                              </>
                            ) : null}
                            {hits > 0 || rule.max_hits ? (
                              <>
                                <span>·</span>
                                <span className="font-mono tabular-nums">
                                  {rule.max_hits ? `${hits}/${rule.max_hits} hits` : `${hits} hits`}
                                </span>
                              </>
                            ) : null}
                          </span>
                        }
                        actions={
                          <div className="flex items-center gap-1.5">
                            {exhausted ? (
                              <Button
                                size="xs"
                                variant="outline"
                                title="Reset hit counter & re-enable"
                                onClick={async () => {
                                  await ipc.resetBreakpointHits(rule.id);
                                  onRefreshRules();
                                  toast.success("Rule re-armed");
                                }}
                              >
                                <ArrowCounterClockwiseIcon size={12} />
                                Re-arm
                              </Button>
                            ) : null}
                            <Switch
                              size="sm"
                              checked={rule.enabled}
                              aria-label={`Toggle breakpoint ${rule.name}`}
                              onCheckedChange={async (checked) => {
                                await ipc.upsertBreakpointRule({ ...rule, enabled: checked });
                                onRefreshRules();
                              }}
                            />
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              title="Duplicate rule"
                              onClick={() => void handleDuplicateBreakpoint(rule)}
                            >
                              <CopySimpleIcon size={13} />
                            </Button>
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              title="Edit rule"
                              onClick={() => openEditBreakpoint(rule)}
                            >
                              <PencilSimpleIcon size={13} />
                            </Button>
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              title="Delete rule"
                              className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                              onClick={async () => {
                                await ipc.deleteBreakpointRule(rule.id);
                                onRefreshRules();
                                toast.success("Breakpoint removed");
                              }}
                            >
                              <TrashIcon size={14} />
                            </Button>
                          </div>
                        }
                      />
                    );
                  })}
                </ResourceList>
              )}
            </SectionCard>

            {/* Local Mocks */}
            <SectionCard
              flush
              title="Local Mocks"
              description="Reply immediately to matching requests with a custom HTTP status, delay, and body. Evaluated before breakpoints."
              badge={
                mocks.length > 0 ? (
                  <Badge variant="secondary" className="font-mono tabular-nums">
                    {mocks.length}
                  </Badge>
                ) : undefined
              }
              actions={
                <Button size="xs" variant="outline" onClick={openNewMock}>
                  <PlusIcon size={13} />
                  Add Mock
                </Button>
              }
            >
              {mocks.length === 0 ? (
                <div className="px-5 py-8 text-center text-xs text-text-secondary">
                  No local mock rules configured.
                </div>
              ) : (
                <ResourceList contained={false}>
                  {mocks.map((rule) => (
                    <ResourceRow
                      key={rule.id}
                      onClick={() => openEditMock(rule)}
                      title={
                        <span className="flex items-center gap-2 font-mono text-xs">
                          <MethodBadge method={rule.method ?? "ANY"} />
                          <span className="truncate font-medium text-text-heading">
                            {rule.path_pattern}
                          </span>
                          <Badge
                            variant="outline"
                            className={cn(
                              "font-mono text-[10.5px] tabular-nums",
                              rule.status >= 500
                                ? "text-destructive"
                                : rule.status >= 400
                                  ? "text-warning"
                                  : "text-success",
                            )}
                          >
                            HTTP {rule.status}
                          </Badge>
                          {rule.delay_ms > 0 ? (
                            <span className="text-[11px] text-text-muted tabular-nums">
                              +{rule.delay_ms}ms
                            </span>
                          ) : null}
                        </span>
                      }
                      subtitle={
                        <span className="truncate font-mono text-[11px] text-text-muted">
                          {rule.body.replace(/\s+/g, " ").slice(0, 96) || "(empty body)"}
                        </span>
                      }
                      actions={
                        <div className="flex items-center gap-2">
                          <Switch
                            size="sm"
                            checked={rule.enabled}
                            aria-label={`Toggle mock ${rule.name}`}
                            onCheckedChange={async (checked) => {
                              await ipc.upsertMockRule({ ...rule, enabled: checked });
                              onRefreshRules();
                            }}
                          />
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            title="Edit mock"
                            onClick={() => openEditMock(rule)}
                          >
                            <PencilSimpleIcon size={13} />
                          </Button>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            title="Delete mock"
                            className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                            onClick={async () => {
                              await ipc.deleteMockRule(rule.id);
                              onRefreshRules();
                              toast.success("Mock rule removed");
                            }}
                          >
                            <TrashIcon size={14} />
                          </Button>
                        </div>
                      }
                    />
                  ))}
                </ResourceList>
              )}
            </SectionCard>
          </div>
        </div>
      )}

      {/* Advanced Breakpoint Rule Sheet */}
      <BreakpointRuleSheet
        open={bpSheetOpen}
        onOpenChange={setBpSheetOpen}
        editingRule={editingBpRule}
        tunnels={tunnels}
        onSaved={onRefreshRules}
      />

      {/* Add / Edit Mock Modal */}
      <Modal
        open={mockModal}
        onOpenChange={setMockModal}
        size="lg"
        title={editingMockId ? "Edit Local Mock Rule" : "New Local Mock Rule"}
        description="Return a custom response directly without forwarding to your local app."
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setMockModal(false)}>
              Cancel
            </Button>
            <Button size="sm" onClick={() => void handleSaveMock()}>
              {editingMockId ? "Save Changes" : "Add Mock"}
            </Button>
          </div>
        }
      >
        <div className="space-y-4">
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <SelectInput
              label="Method"
              value={mockMethod}
              onChange={setMockMethod}
              options={HTTP_METHOD_OPTIONS}
            />
            <NumberInput
              label="HTTP Status"
              min={100}
              max={599}
              placeholder="200"
              value={mockStatus}
              onChange={setMockStatus}
            />
            <NumberInput
              label="Delay (ms)"
              optional
              min={0}
              max={60000}
              placeholder="0"
              value={mockDelayMs}
              onChange={setMockDelayMs}
            />
          </div>
          <TextInput
            label="Path Pattern"
            placeholder="/api/health"
            value={mockPath}
            onChange={setMockPath}
          />
          <CodeInput
            label="Response Body (JSON)"
            language="json"
            value={mockBody}
            onChange={setMockBody}
            minHeight="140px"
            maxHeight="260px"
          />
        </div>
      </Modal>
    </div>
  );
}
