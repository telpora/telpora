import { useMemo, useState } from "react";
import {
  ActivityIcon,
  ArrowRightIcon,
  ArrowSquareOutIcon,
  ClockIcon,
  CpuIcon,
  FolderOpenIcon,
  GlobeIcon,
  LightningIcon,
  PauseCircleIcon,
  PlayIcon,
  PlugsConnectedIcon,
  PlusIcon,
  QrCodeIcon,
  ShieldIcon,
  StackIcon,
  StopCircleIcon,
  WarningCircleIcon,
  WaveformIcon,
} from "@phosphor-icons/react";
import type {
  BreakpointRule,
  CapturedExchange,
  CliInstallStatus,
  DaemonHealth,
  DiscoveredService,
  Edition,
  ManagedTunnel,
  MockRule,
  PausedRequest,
  ProfileSnapshot,
  SavedStack,
  SavedTarget,
  TrafficStats,
} from "@telpora/shared";
import {
  AlertBanner,
  Badge,
  Button,
  CopyButton,
  EmptyState,
  FeatureIllustration,
  Input,
  InputGroup,
  InputGroupActions,
  MethodBadge,
  MetricRow,
  OverviewCard,
  ProtocolBadge,
  ResourceList,
  ResourceRow,
  SectionCard,
  SegmentedControl,
  SplitLayout,
  StatCard,
  StatusBadge,
  StatusDot,
  cn,
  toast,
} from "@telpora/ui";
import { formatDuration, formatUnixMs } from "../lib/format";
import { ipc, openExternalUrl, pickFolderDialog } from "../lib/ipc";
import { isWindows } from "../lib/platform";
import { matchesServiceTunnel } from "../lib/services";

export interface HomePageProps {
  snapshot: ProfileSnapshot | null;
  edition: Edition;
  health: DaemonHealth | null;
  cliStatus: CliInstallStatus | null;
  tunnels: ManagedTunnel[];
  entries: CapturedExchange[];
  services: DiscoveredService[];
  savedTargets: SavedTarget[];
  savedStacks: SavedStack[];
  stats: TrafficStats | null;
  pausedRequests: PausedRequest[];
  breakpoints: BreakpointRule[];
  mocks: MockRule[];
  onOpenDrawer: (mode: "http" | "static" | "tcp", target?: string) => void;
  onSelectTunnel: (tunnelId: string) => void;
  onOpenTunnelsTab: (tab: "active" | "detected" | "folders") => void;
  onInspectTunnel: (scopeKey: string, entryId?: string | null) => void;
  onOpenPaused: () => void;
  onOpenRules: () => void;
  onOpenStacks: () => void;
  onOpenTraffic: () => void;
  onOpenMcp: () => void;
  onOpenDaemon: () => void;
  onShowQr: (url: string, label: string) => void;
  onStopTunnel: (id: string) => Promise<void>;
  onTunnelStarted: (tunnel: ManagedTunnel) => void;
  onRefreshStacks: () => void;
}

export function HomePage({
  snapshot,
  edition,
  health,
  tunnels,
  entries,
  services,
  savedTargets = [],
  savedStacks,
  stats,
  pausedRequests,
  breakpoints,
  mocks,
  onOpenDrawer,
  onSelectTunnel,
  onOpenTunnelsTab,
  onInspectTunnel,
  onOpenPaused,
  onOpenRules,
  onOpenStacks,
  onOpenTraffic,
  onShowQr,
  onStopTunnel,
  onTunnelStarted,
  onRefreshStacks,
}: HomePageProps) {
  const [mode, setMode] = useState<"http" | "static" | "tcp">("http");
  const [target, setTarget] = useState("3000");
  const [starting, setStarting] = useState(false);
  const [sharingFolderId, setSharingFolderId] = useState<string | null>(null);
  const [busyStackId, setBusyStackId] = useState<string | null>(null);

  const savedStaticFolders = useMemo(
    () => savedTargets.filter((t) => t.kind === "static"),
    [savedTargets],
  );

  const isOffline = snapshot?.auth_state === "offline";
  const has5xx = (stats?.errors_5xx ?? 0) > 0;
  const hasPaused = pausedRequests.length > 0;

  const workspaceLabel =
    edition === "cloud"
      ? (snapshot?.active_workspace?.name ?? "Telpora Cloud")
      : (snapshot?.profile.name ?? "Self-Hosted");

  const tunnelBreakdown = useMemo(() => {
    let http = 0;
    let folder = 0;
    let tcp = 0;
    for (const t of tunnels) {
      if (t.kind === "tcp") tcp += 1;
      else if (t.kind === "static_folder") folder += 1;
      else http += 1;
    }
    return { http, folder, tcp };
  }, [tunnels]);

  const exposedServiceCount = useMemo(
    () =>
      services.filter((svc) => tunnels.some((t) => matchesServiceTunnel(svc, t))).length,
    [services, tunnels],
  );

  const recentTraffic = useMemo(() => entries.slice(0, 6), [entries]);
  const errorCount = (stats?.errors_4xx ?? 0) + (stats?.errors_5xx ?? 0);
  const streamCount = (stats?.ws_entries ?? 0) + (stats?.sse_entries ?? 0);
  const rulesCount = breakpoints.length + mocks.length;

  const handleQuickExpose = async (e?: React.FormEvent) => {
    e?.preventDefault();
    const clean = target.trim();
    if (!clean) {
      toast.error(mode === "static" ? "Choose a folder path." : "Enter a local port or URL.");
      return;
    }
    setStarting(true);
    try {
      let tunnel: ManagedTunnel;
      if (mode === "tcp") {
        tunnel = await ipc.startTcpTunnel({ target: clean, apply_saved: true });
      } else if (mode === "static") {
        tunnel = await ipc.startStaticFolderTunnel({
          folder_path: clean,
          spa: true,
          save_target: true,
        });
      } else {
        tunnel = await ipc.startHttpTunnel({ target: clean, apply_saved: true });
      }
      toast.success(`Exposed ${tunnel.public_urls[0] ?? tunnel.name}`);
      onTunnelStarted(tunnel);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setStarting(false);
    }
  };

  const handlePickFolder = async () => {
    const folder = await pickFolderDialog("Share static folder");
    if (!folder) return;
    setMode("static");
    setTarget(folder);
  };

  const handleQuickShareFolder = async (folder: SavedTarget) => {
    setSharingFolderId(folder.id);
    try {
      const tunnel = await ipc.startSavedTarget(folder.id);
      const label =
        folder.name || folder.target.split(/[\\/]/).filter(Boolean).pop() || folder.target;
      toast.success(`Shared ${label} → ${tunnel.public_urls[0] ?? ""}`);
      onTunnelStarted(tunnel);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setSharingFolderId(null);
    }
  };

  const handleLaunchStack = async (stack: SavedStack) => {
    setBusyStackId(stack.id);
    try {
      const tunnel = await ipc.startSavedStack(stack.id);
      toast.success(`Started stack ${stack.name}`);
      onRefreshStacks();
      onTunnelStarted(tunnel);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyStackId(null);
    }
  };

  return (
    <div className="space-y-6">
      {/* Workspace Header */}
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div className="space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <h1 className="text-[22px] font-semibold tracking-[-0.025em] text-text-heading">
              {workspaceLabel}
            </h1>
            {health && !health.ok ? (
              <StatusBadge status="warning" label="Service Offline" />
            ) : null}
          </div>
          <p className="text-xs text-text-secondary">
            Expose local apps, inspect live traffic, and launch saved stacks.
          </p>
        </div>

        <Button size="sm" variant="outline" onClick={() => onOpenDrawer(mode, target)}>
          <PlusIcon size={14} />
          New Tunnel
        </Button>
      </div>

      {/* Attention-only strip */}
      {isOffline || hasPaused || has5xx ? (
        <AlertBanner
          variant={isOffline || hasPaused ? "warning" : "destructive"}
          title={
            isOffline
              ? "Offline — reconnecting to server"
              : hasPaused
                ? `${pausedRequests.length} request${pausedRequests.length === 1 ? "" : "s"} paused on a breakpoint`
                : `${stats?.errors_5xx} server error (5xx) response${stats?.errors_5xx === 1 ? "" : "s"} captured`
          }
          description={
            isOffline
              ? "Active local tunnels continue forwarding while reconnecting."
              : hasPaused
                ? "Inspect, modify, forward, or drop paused traffic in the Traffic workbench."
                : "Open Traffic to inspect recent server errors."
          }
          action={
            hasPaused ? (
              <Button size="xs" variant="outline" onClick={onOpenPaused}>
                Review Paused
              </Button>
            ) : has5xx ? (
              <Button size="xs" variant="outline" onClick={onOpenTraffic}>
                Inspect Errors
              </Button>
            ) : undefined
          }
        />
      ) : null}

      {/* Planned 4-Card Operational KPI Strip */}
      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <StatCard
          label="Active Tunnels"
          value={tunnels.length}
          hint={
            tunnels.length > 0
              ? [
                  tunnelBreakdown.http > 0 ? `${tunnelBreakdown.http} HTTP` : null,
                  tunnelBreakdown.folder > 0 ? `${tunnelBreakdown.folder} Static` : null,
                  tunnelBreakdown.tcp > 0 ? `${tunnelBreakdown.tcp} TCP` : null,
                ]
                  .filter(Boolean)
                  .join(" · ") || "Ready to expose"
              : "Ready to expose"
          }
          icon={<PlugsConnectedIcon size={18} weight="duotone" />}
        />
        <StatCard
          label="Captured Traffic"
          value={(stats?.total_entries ?? 0).toLocaleString()}
          hint={
            stats && stats.total_entries > 0
              ? `Avg ${formatDuration(stats.avg_duration_ms)} · ${errorCount} err`
              : "HTTP, WebSocket & SSE"
          }
          icon={<WaveformIcon size={18} weight="duotone" />}
        />
        <StatCard
          label="Detected Services"
          value={services.length}
          hint={
            services.length > 0
              ? `${exposedServiceCount} exposed · ${savedStaticFolders.length} saved folders`
              : `${savedStaticFolders.length} saved static folder${savedStaticFolders.length === 1 ? "" : "s"}`
          }
          icon={<CpuIcon size={18} weight="duotone" />}
        />
        <StatCard
          label="Saved Stacks"
          value={savedStacks.length}
          hint={
            savedStacks.length > 0
              ? "Multi-service blueprints"
              : "Define telpora.toml stacks"
          }
          icon={<StackIcon size={18} weight="duotone" />}
        />
      </div>

      <SplitLayout
        asideWidth="md"
        aside={
          <>
            {/* Traffic Summary */}
            <OverviewCard
              icon={<ActivityIcon weight="duotone" />}
              title="Traffic Summary"
              action={
                <Button size="xs" variant="ghost" onClick={onOpenTraffic}>
                  Stream
                  <ArrowRightIcon size={12} />
                </Button>
              }
            >
              <MetricRow
                icon={<WarningCircleIcon weight="duotone" />}
                iconTone={
                  (stats?.errors_5xx ?? 0) > 0
                    ? "destructive"
                    : (stats?.errors_4xx ?? 0) > 0
                      ? "warning"
                      : "neutral"
                }
                label="4xx / 5xx Errors"
                value={
                  errorCount > 0
                    ? `${stats?.errors_4xx ?? 0} / ${stats?.errors_5xx ?? 0}`
                    : "0"
                }
                mono={errorCount > 0}
                onClick={onOpenTraffic}
              />
              <MetricRow
                icon={<ClockIcon weight="duotone" />}
                iconTone="neutral"
                label="Avg Latency"
                value={stats && stats.total_entries > 0 ? formatDuration(stats.avg_duration_ms) : "—"}
                mono
              />
              <MetricRow
                icon={<LightningIcon weight="duotone" />}
                iconTone={streamCount > 0 ? "info" : "neutral"}
                label="WS / SSE Streams"
                value={streamCount}
                onClick={onOpenTraffic}
              />
              <MetricRow
                icon={<ShieldIcon weight="duotone" />}
                iconTone={rulesCount > 0 ? "accent" : "neutral"}
                label="Breakpoints & Mocks"
                value={rulesCount}
                onClick={onOpenRules}
              />
              {pausedRequests.length > 0 ? (
                <MetricRow
                  icon={<PauseCircleIcon weight="duotone" />}
                  iconTone="warning"
                  label="Paused Requests"
                  value={pausedRequests.length}
                  onClick={onOpenPaused}
                />
              ) : null}
            </OverviewCard>

            {/* Saved Static Folders & Stacks Quick Launcher */}
            {savedStaticFolders.length > 0 || savedStacks.length > 0 ? (
              <SectionCard
                flush
                icon={<FolderOpenIcon weight="duotone" />}
                title="Quick Launch"
                description="Re-share remembered static folders or start saved stacks."
                actions={
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() =>
                      savedStaticFolders.length > 0
                        ? onOpenTunnelsTab("folders")
                        : onOpenStacks()
                    }
                  >
                    All
                    <ArrowRightIcon size={12} />
                  </Button>
                }
              >
                <ResourceList contained={false}>
                  {savedStaticFolders.slice(0, 3).map((folder) => {
                    const liveTunnel = tunnels.find(
                      (t) =>
                        t.kind === "static_folder" &&
                        (t.saved_target_id === folder.id || t.local_target === folder.target),
                    );
                    const label =
                      folder.name ||
                      folder.target.split(/[\\/]/).filter(Boolean).pop() ||
                      folder.target;
                    return (
                      <ResourceRow
                        key={folder.id}
                        leading={<FolderOpenIcon size={15} weight="duotone" />}
                        title={<span className="truncate text-xs">{label}</span>}
                        subtitle={
                          <span className="truncate font-mono text-[11px]">{folder.target}</span>
                        }
                        actions={
                          liveTunnel ? (
                            <Button
                              size="xs"
                              variant="ghost"
                              className="text-success hover:bg-success-soft hover:text-success"
                              onClick={() => onSelectTunnel(liveTunnel.id)}
                            >
                              Live
                              <ArrowRightIcon size={12} />
                            </Button>
                          ) : (
                            <Button
                              size="xs"
                              variant="outline"
                              disabled={sharingFolderId === folder.id}
                              onClick={() => void handleQuickShareFolder(folder)}
                            >
                              {sharingFolderId === folder.id ? "…" : "Share"}
                            </Button>
                          )
                        }
                      />
                    );
                  })}
                  {savedStacks.slice(0, 3).map((stack) => (
                    <ResourceRow
                      key={stack.id}
                      leading={<StackIcon size={15} weight="duotone" />}
                      title={<span className="truncate text-xs">{stack.name}</span>}
                      subtitle={
                        <span className="truncate text-[11px]">
                          {stack.description || "Saved stack"}
                        </span>
                      }
                      actions={
                        <Button
                          size="xs"
                          variant="outline"
                          disabled={busyStackId === stack.id}
                          onClick={() => void handleLaunchStack(stack)}
                        >
                          <PlayIcon size={11} weight="fill" />
                          {busyStackId === stack.id ? "…" : "Start"}
                        </Button>
                      }
                    />
                  ))}
                </ResourceList>
              </SectionCard>
            ) : null}
          </>
        }
      >
        {/* Quick Expose with Connected InputGroup */}
        <SectionCard
          icon={<LightningIcon weight="duotone" />}
          iconTone="accent"
          title="Quick Expose"
          description="Forward a local port, static build folder, or raw TCP service."
          actions={
            <SegmentedControl<"http" | "static" | "tcp">
              size="sm"
              ariaLabel="Quick expose protocol"
              value={mode}
              onValueChange={(next) => {
                setMode(next);
                if (next === "tcp" && target === "3000") setTarget("5432");
                if (next === "http" && target === "5432") setTarget("3000");
              }}
              options={[
                { value: "http", label: "HTTP", icon: <GlobeIcon /> },
                { value: "static", label: "Folder", icon: <FolderOpenIcon /> },
                { value: "tcp", label: "TCP", icon: <PlugsConnectedIcon /> },
              ]}
            />
          }
        >
          <form onSubmit={(e) => void handleQuickExpose(e)}>
            <InputGroup>
              <Input
                type="text"
                value={target}
                onChange={(e) => setTarget(e.target.value)}
                placeholder={
                  mode === "static"
                    ? isWindows
                      ? "C:\\path\\to\\dist"
                      : "/path/to/dist"
                    : mode === "tcp"
                      ? "5432 or localhost:5432"
                      : "3000 or http://localhost:8000"
                }
                className="font-mono text-[13px]"
              />
              <InputGroupActions>
                {mode === "static" ? (
                  <Button
                    type="button"
                    size="xs"
                    variant="secondary"
                    onClick={() => void handlePickFolder()}
                  >
                    <FolderOpenIcon size={14} />
                    Browse…
                  </Button>
                ) : null}
                <button
                  type="submit"
                  disabled={starting}
                  className="flex h-8 shrink-0 items-center gap-1.5 rounded-lg bg-brand-accent px-3.5 text-xs font-semibold text-brand-accent-foreground transition-all hover:brightness-95 active:scale-[0.99] disabled:opacity-50"
                >
                  <LightningIcon size={13} weight="fill" />
                  <span>{starting ? "Starting…" : "Expose"}</span>
                </button>
              </InputGroupActions>
            </InputGroup>
          </form>
        </SectionCard>

        {/* Active Tunnels */}
        <SectionCard
          flush
          icon={<PlugsConnectedIcon weight="duotone" />}
          title="Active Tunnels"
          badge={
            tunnels.length > 0 ? (
              <Badge variant="secondary" className="font-mono tabular-nums">
                {tunnels.length} live
              </Badge>
            ) : undefined
          }
          actions={
            <Button size="xs" variant="ghost" onClick={() => onOpenTunnelsTab("detected")}>
              <span>
                {services.length > 0
                  ? `${services.length} Detected Services`
                  : "Browse Tunnels"}
              </span>
              <ArrowRightIcon size={12} />
            </Button>
          }
        >
          {tunnels.length === 0 ? (
            <div className="p-6">
              <EmptyState
                compact
                illustration={<FeatureIllustration name="tunnels" size="md" />}
                title="No active tunnels"
                description="Enter a local port above, or jump to Detected Services in Tunnels to expose a running dev server in one click."
                action={
                  services.length > 0 ? (
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => onOpenTunnelsTab("detected")}
                    >
                      View {services.length} Detected Service{services.length === 1 ? "" : "s"}
                    </Button>
                  ) : undefined
                }
              />
            </div>
          ) : (
            <ResourceList contained={false}>
              {tunnels.map((tunnel) => {
                const primaryUrl = tunnel.public_urls[0] ?? "";
                const status =
                  tunnel.status === "connected"
                    ? "active"
                    : tunnel.status === "reconnecting"
                      ? "warning"
                      : "inactive";

                return (
                  <ResourceRow
                    key={tunnel.id}
                    onClick={() => onSelectTunnel(tunnel.id)}
                    leading={<StatusDot status={status} pulse={status === "active"} />}
                    title={
                      <>
                        <span className="truncate">{tunnel.name}</span>
                        <ProtocolBadge protocol={tunnel.kind} />
                        {tunnel.origin === "mcp" ? <ProtocolBadge protocol="MCP" /> : null}
                      </>
                    }
                    subtitle={
                      <span className="flex min-w-0 items-center gap-1.5 font-mono">
                        <span className="truncate text-text-title">
                          {primaryUrl || tunnel.local_target}
                        </span>
                        {primaryUrl ? (
                          <>
                            <span className="text-text-hint">→</span>
                            <span className="truncate">{tunnel.local_target}</span>
                          </>
                        ) : null}
                      </span>
                    }
                    actions={
                      <div className="flex items-center gap-1">
                        {primaryUrl ? (
                          <>
                            <CopyButton value={primaryUrl} size="icon-xs" />
                            {primaryUrl.startsWith("http") ? (
                              <Button
                                size="icon-xs"
                                variant="ghost"
                                title="Open in browser"
                                onClick={() => void openExternalUrl(primaryUrl)}
                              >
                                <ArrowSquareOutIcon size={14} />
                              </Button>
                            ) : null}
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              title="QR Code"
                              onClick={() => onShowQr(primaryUrl, tunnel.name)}
                            >
                              <QrCodeIcon size={14} />
                            </Button>
                          </>
                        ) : null}
                        {tunnel.kind !== "tcp" ? (
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            title="Inspect traffic"
                            onClick={() => onInspectTunnel(tunnel.scope_key)}
                          >
                            <WaveformIcon size={14} />
                          </Button>
                        ) : null}
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          title="Stop tunnel"
                          className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                          onClick={() => void onStopTunnel(tunnel.id)}
                        >
                          <StopCircleIcon size={15} />
                        </Button>
                      </div>
                    }
                  />
                );
              })}
            </ResourceList>
          )}
        </SectionCard>

        {/* Recent Traffic Feed */}
        <SectionCard
          flush
          icon={<WaveformIcon weight="duotone" />}
          title="Recent Traffic"
          description="Latest HTTP requests, webhooks, and streams across your tunnels."
          actions={
            <Button size="xs" variant="ghost" onClick={onOpenTraffic}>
              Open Inspector
              <ArrowRightIcon size={12} />
            </Button>
          }
        >
          {recentTraffic.length === 0 ? (
            <div className="px-5 py-7 text-center text-xs text-text-secondary">
              No requests captured yet. Requests sent through any active tunnel appear here live.
            </div>
          ) : (
            <div className="divide-y divide-border-subtle">
              {recentTraffic.map((entry) => (
                <button
                  key={entry.id}
                  type="button"
                  onClick={() => onInspectTunnel(entry.scope_key, entry.id)}
                  className="flex w-full items-center justify-between gap-3 px-5 py-2.5 text-left text-xs transition-colors hover:bg-surface-hover"
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    <span
                      className={cn(
                        "w-8 shrink-0 font-mono text-xs font-semibold tabular-nums",
                        entry.status >= 500
                          ? "text-destructive"
                          : entry.status >= 400
                            ? "text-warning"
                            : entry.status >= 300
                              ? "text-info"
                              : "text-success",
                      )}
                    >
                      {entry.status || "—"}
                    </span>
                    <MethodBadge method={entry.method} />
                    <span className="truncate font-mono text-text-heading">{entry.path}</span>
                    {entry.decoded_webhook ? (
                      <Badge variant="secondary" className="hidden shrink-0 text-[10px] sm:inline-flex">
                        {entry.decoded_webhook.provider}
                      </Badge>
                    ) : null}
                  </div>
                  <span className="shrink-0 font-mono text-[11px] text-text-muted tabular-nums">
                    {formatDuration(entry.duration_ms)} · {formatUnixMs(entry.timestamp_unix_ms)}
                  </span>
                </button>
              ))}
            </div>
          )}
        </SectionCard>
      </SplitLayout>
    </div>
  );
}
