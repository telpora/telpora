import { useEffect, useState } from "react";
import {
  PauseCircleIcon,
  PlayIcon,
  PlusIcon,
  ShieldIcon,
  TrashIcon,
  WaveformIcon,
  XCircleIcon,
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
import { Button, EmptyState, Modal, SwitchInput, TextInput, cn, toast } from "@telpora/ui";
import { ipc } from "../lib/ipc";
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
  initialTab?: "stream" | "paused" | "rules";
  initialScopeFilter?: string | null;
  initialEntryId?: string | null;
  onSelectTunnel: (tunnelId: string) => void;
  onRefresh: () => void;
  onRefreshRules: () => void;
  onSaveGeneratedDecoder?: (toml: string) => void;
}

type TrafficTab = "stream" | "paused" | "rules";

export function TrafficPage({
  entries,
  tunnels,
  stats,
  pausedScopes,
  breakpoints,
  pausedRequests,
  mocks,
  aiConfig,
  initialTab = "stream",
  initialScopeFilter,
  initialEntryId,
  onSelectTunnel,
  onRefresh,
  onRefreshRules,
  onSaveGeneratedDecoder,
}: TrafficPageProps) {
  const [tab, setTab] = useState<TrafficTab>(initialTab);
  const [bpModal, setBpModal] = useState(false);
  const [bpMethod, setBpMethod] = useState("");
  const [bpPath, setBpPath] = useState("/api/*");

  const [mockModal, setMockModal] = useState(false);
  const [mockMethod, setMockMethod] = useState("GET");
  const [mockPath, setMockPath] = useState("/api/mock");
  const [mockStatus, setMockStatus] = useState("200");
  const [mockBody, setMockBody] = useState('{"ok": true}');

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab]);

  const handleResolvePaused = async (
    pauseId: string,
    action: "continue" | "abort",
  ) => {
    try {
      await ipc.resolvePausedRequest(
        pauseId,
        action === "continue" ? { action: "continue" } : { action: "abort", reason: "Dropped in Workbench" },
      );
      toast.success(action === "continue" ? "Request forwarded" : "Request dropped");
      onRefreshRules();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCreateBreakpoint = async () => {
    try {
      const id = crypto.randomUUID();
      const pattern = bpPath.trim() || "*";
      await ipc.upsertBreakpointRule({
        id,
        name: `${bpMethod.trim() || "ANY"} ${pattern}`,
        enabled: true,
        scope_key: null,
        method: bpMethod.trim() ? bpMethod.trim().toUpperCase() : null,
        path_pattern: pattern,
      });
      setBpModal(false);
      setBpMethod("");
      setBpPath("/api/*");
      onRefreshRules();
      toast.success("Breakpoint rule added");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCreateMock = async () => {
    try {
      const id = crypto.randomUUID();
      const pattern = mockPath.trim() || "*";
      await ipc.upsertMockRule({
        id,
        name: `${mockMethod.trim() || "ANY"} ${pattern}`,
        enabled: true,
        scope_key: null,
        method: mockMethod.trim() ? mockMethod.trim().toUpperCase() : null,
        path_pattern: pattern,
        status: Number(mockStatus) || 200,
        headers: [["content-type", "application/json"]],
        body: mockBody,
        delay_ms: 0,
      });
      setMockModal(false);
      onRefreshRules();
      toast.success("Mock rule added");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div className="telpora-view-enter flex min-h-0 flex-1 flex-col overflow-hidden">
      {/* Native Segmented Tab Bar */}
      <div className="flex shrink-0 items-center justify-between border-b border-border/50 px-5 py-2">
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => setTab("stream")}
            className={cn(
              "inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs font-medium transition-colors",
              tab === "stream"
                ? "bg-foreground/[0.08] text-foreground"
                : "text-muted-foreground hover:text-foreground",
            )}
          >
            <WaveformIcon size={13} />
            <span>Live Stream</span>
          </button>
          <button
            type="button"
            onClick={() => setTab("paused")}
            className={cn(
              "inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs font-medium transition-colors",
              tab === "paused"
                ? "bg-foreground/[0.08] text-foreground"
                : "text-muted-foreground hover:text-foreground",
            )}
          >
            <PauseCircleIcon size={13} />
            <span>Paused</span>
            {pausedRequests.length > 0 ? (
              <span className="rounded-full bg-warning px-1.5 py-0.2 font-mono text-[10px] font-semibold text-warning-foreground tabular-nums">
                {pausedRequests.length}
              </span>
            ) : null}
          </button>
          <button
            type="button"
            onClick={() => setTab("rules")}
            className={cn(
              "inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs font-medium transition-colors",
              tab === "rules"
                ? "bg-foreground/[0.08] text-foreground"
                : "text-muted-foreground hover:text-foreground",
            )}
          >
            <ShieldIcon size={13} />
            <span>Rules</span>
            {breakpoints.length + mocks.length > 0 ? (
              <span className="font-mono text-[11px] text-muted-foreground tabular-nums">
                {breakpoints.length + mocks.length}
              </span>
            ) : null}
          </button>
        </div>

        {tab === "rules" ? (
          <div className="flex items-center gap-1.5">
            <Button size="sm" variant="outline" onClick={() => setBpModal(true)}>
              <PlusIcon size={13} className="mr-1" />
              Breakpoint
            </Button>
            <Button size="sm" variant="outline" onClick={() => setMockModal(true)}>
              <PlusIcon size={13} className="mr-1" />
              Mock
            </Button>
          </div>
        ) : null}
      </div>

      {/* Body */}
      {tab === "stream" ? (
        <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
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
            onSaveGeneratedDecoder={onSaveGeneratedDecoder}
          />
        </div>
      ) : tab === "paused" ? (
        <div className="min-h-0 flex-1 overflow-y-auto p-6">
          {pausedRequests.length === 0 ? (
            <EmptyState
              icon={<PauseCircleIcon size={24} weight="duotone" />}
              title="No paused requests"
              description="Requests matching an active breakpoint rule will pause here so you can forward or drop them."
            />
          ) : (
            <div className="mx-auto max-w-[820px] divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
              {pausedRequests.map((req) => (
                <div
                  key={req.id}
                  className="flex items-center justify-between gap-4 px-4 py-3"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-2 font-mono text-xs">
                      <span className="font-semibold text-warning">{req.method}</span>
                      <span className="truncate text-foreground">{req.path}</span>
                    </div>
                    <div className="mt-0.5 text-[11px] text-muted-foreground">
                      Tunnel: <span className="font-mono">{req.scope_key}</span>
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-1.5">
                    <Button
                      size="sm"
                      onClick={() => void handleResolvePaused(req.id, "continue")}
                    >
                      <PlayIcon size={13} className="mr-1" />
                      Forward
                    </Button>
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => void handleResolvePaused(req.id, "abort")}
                    >
                      <XCircleIcon size={13} className="mr-1" />
                      Drop
                    </Button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto p-6">
          <div className="mx-auto max-w-[840px] space-y-6">
            {/* Breakpoints */}
            <section className="space-y-2.5">
              <div className="flex items-center justify-between">
                <h2 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
                  Breakpoints
                </h2>
              </div>
              {breakpoints.length === 0 ? (
                <div className="rounded-xl border border-dashed border-border/60 px-4 py-6 text-center text-xs text-muted-foreground">
                  No breakpoint rules configured.
                </div>
              ) : (
                <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                  {breakpoints.map((rule) => (
                    <div
                      key={rule.id}
                      className="flex items-center justify-between gap-3 px-4 py-2.5 text-xs"
                    >
                      <div className="flex min-w-0 items-center gap-2.5 font-mono">
                        <span className="rounded bg-muted px-1.5 py-0.5 text-[11px]">
                          {rule.method ?? "ANY"}
                        </span>
                        <span className="truncate text-foreground">{rule.path_pattern}</span>
                      </div>
                      <div className="flex items-center gap-2">
                        <SwitchInput
                          label=""
                          checked={rule.enabled}
                          onChange={async (checked) => {
                            await ipc.upsertBreakpointRule({ ...rule, enabled: checked });
                            onRefreshRules();
                          }}
                        />
                        <button
                          type="button"
                          onClick={async () => {
                            await ipc.deleteBreakpointRule(rule.id);
                            onRefreshRules();
                          }}
                          className="text-muted-foreground hover:text-destructive"
                        >
                          <TrashIcon size={14} />
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </section>

            {/* Local Mocks */}
            <section className="space-y-2.5">
              <h2 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
                Local Mocks
              </h2>
              {mocks.length === 0 ? (
                <div className="rounded-xl border border-dashed border-border/60 px-4 py-6 text-center text-xs text-muted-foreground">
                  No local mock rules configured.
                </div>
              ) : (
                <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                  {mocks.map((rule) => (
                    <div
                      key={rule.id}
                      className="flex items-center justify-between gap-3 px-4 py-2.5 text-xs"
                    >
                      <div className="flex min-w-0 items-center gap-2.5 font-mono">
                        <span className="rounded bg-muted px-1.5 py-0.5 text-[11px]">
                          {rule.method ?? "ANY"}
                        </span>
                        <span className="truncate text-foreground">{rule.path_pattern}</span>
                        <span className="text-muted-foreground">→ {rule.status}</span>
                      </div>
                      <div className="flex items-center gap-2">
                        <SwitchInput
                          label=""
                          checked={rule.enabled}
                          onChange={async (checked) => {
                            await ipc.upsertMockRule({ ...rule, enabled: checked });
                            onRefreshRules();
                          }}
                        />
                        <button
                          type="button"
                          onClick={async () => {
                            await ipc.deleteMockRule(rule.id);
                            onRefreshRules();
                          }}
                          className="text-muted-foreground hover:text-destructive"
                        >
                          <TrashIcon size={14} />
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </section>
          </div>
        </div>
      )}

      {/* Add Breakpoint Modal */}
      <Modal
        open={bpModal}
        onOpenChange={setBpModal}
        title="New Breakpoint Rule"
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setBpModal(false)}>
              Cancel
            </Button>
            <Button size="sm" onClick={() => void handleCreateBreakpoint()}>
              Add Rule
            </Button>
          </div>
        }
      >
        <div className="space-y-3">
          <TextInput
            label="HTTP Method"
            placeholder="POST (leave blank for any)"
            value={bpMethod}
            onChange={setBpMethod}
          />
          <TextInput
            label="Path Pattern"
            placeholder="/webhooks/*"
            value={bpPath}
            onChange={setBpPath}
          />
        </div>
      </Modal>

      {/* Add Mock Modal */}
      <Modal
        open={mockModal}
        onOpenChange={setMockModal}
        title="New Local Mock Rule"
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setMockModal(false)}>
              Cancel
            </Button>
            <Button size="sm" onClick={() => void handleCreateMock()}>
              Add Mock
            </Button>
          </div>
        }
      >
        <div className="space-y-3">
          <div className="grid grid-cols-2 gap-3">
            <TextInput
              label="Method"
              placeholder="GET"
              value={mockMethod}
              onChange={setMockMethod}
            />
            <TextInput
              label="HTTP Status"
              placeholder="200"
              value={mockStatus}
              onChange={setMockStatus}
            />
          </div>
          <TextInput
            label="Path Pattern"
            placeholder="/api/health"
            value={mockPath}
            onChange={setMockPath}
          />
          <TextInput
            label="JSON Body"
            placeholder='{"ok": true}'
            value={mockBody}
            onChange={setMockBody}
          />
        </div>
      </Modal>
    </div>
  );
}
