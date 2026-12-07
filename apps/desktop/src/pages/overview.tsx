import { useMemo } from "react";
import {
  ArrowClockwiseIcon,
  ArrowCounterClockwiseIcon,
  ArrowRightIcon,
  ArrowSquareOutIcon,
  FolderSimplePlusIcon,
  GlobeIcon,
  LightningIcon,
  PauseCircleIcon,
  PlugsConnectedIcon,
  PlusIcon,
  QrCodeIcon,
  RobotIcon,
  ShieldWarningIcon,
  StopIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";
import type {
  CapturedExchange,
  CliInstallStatus,
  DaemonHealth,
  DiscoveredService,
  ManagedTunnel,
  PausedRequest,
  ProfileSnapshot,
  TrafficStats,
} from "@telpora/shared";
import {
  AlertBanner,
  Badge,
  Button,
  CopyButton,
  EmptyState,
  PageHeader,
  StatusBadge,
  toast,
} from "@telpora/ui";
import { formatDuration } from "../lib/format";
import { ipc, openExternalUrl } from "../lib/ipc";

interface OverviewPageProps {
  health: DaemonHealth | null;
  profileSnapshot: ProfileSnapshot | null;
  tunnels: ManagedTunnel[];
  entries: CapturedExchange[];
  paused: PausedRequest[];
  stats: TrafficStats | null;
  services: DiscoveredService[];
  cliStatus: CliInstallStatus | null;
  onQuickShare: (prefillTarget?: string) => void;
  onShareFolder: () => void;
  onOpenTunnel: (id: string) => void;
  onInspectEntry: (entryId: string) => void;
  onStopTunnel: (id: string) => void;
  onShowQr: (url: string, label: string) => void;
  onNavigate: (view: string) => void;
  onInstallCli: () => void;
  onRefresh: () => void;
}

function getGreeting(): string {
  const hour = new Date().getHours();
  if (hour < 12) return "Good morning";
  if (hour < 18) return "Good afternoon";
  return "Good evening";
}

function formatUptime(secs: number): string {
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}h ${mins % 60}m`;
  return `${Math.floor(hrs / 24)}d ${hrs % 24}h`;
}

export function OverviewPage({
  health,
  profileSnapshot,
  tunnels,
  entries,
  paused,
  stats,
  services,
  cliStatus,
  onQuickShare,
  onShareFolder,
  onOpenTunnel,
  onInspectEntry,
  onStopTunnel,
  onShowQr,
  onNavigate,
  onInstallCli,
  onRefresh,
}: OverviewPageProps) {
  const showCliPrompt =
    cliStatus?.state === "not_installed" || cliStatus?.state === "outdated";

  const tunnelBreakdown = useMemo(() => {
    let http = 0;
    let tcp = 0;
    let stat = 0;
    for (const t of tunnels) {
      if (t.kind === "tcp") tcp += 1;
      else if (t.kind === "static") stat += 1;
      else http += 1;
    }
    return { http, tcp, stat };
  }, [tunnels]);

  // Live 12-bucket sparkline & status distribution derived from captured traffic
  const analytics = useMemo(() => {
    let ok2xx = 0;
    let redir3xx = 0;
    let err4xx = 0;
    let err5xx = 0;
    let webhooks = 0;
    const buckets = new Array<number>(12).fill(0);

    const now = Date.now();
    const spanMs = 12 * 60 * 1000; // last 12 minutes (1m/bucket) or spread across recent entries
    const oldest = entries.length > 0 ? entries[entries.length - 1].timestamp_unix_ms : now - spanMs;
    const windowMs = Math.max(60_000, Math.min(spanMs, now - oldest + 1000));

    for (const e of entries) {
      if (e.decoded_webhook) webhooks += 1;
      if (e.status >= 200 && e.status < 300) ok2xx += 1;
      else if (e.status >= 300 && e.status < 400) redir3xx += 1;
      else if (e.status >= 400 && e.status < 500) err4xx += 1;
      else if (e.status >= 500) err5xx += 1;

      const age = Math.max(0, now - e.timestamp_unix_ms);
      if (age <= windowMs) {
        const idx = Math.min(11, Math.max(0, 11 - Math.floor((age / windowMs) * 12)));
        buckets[idx] += 1;
      }
    }

    const total = entries.length;
    const maxBucket = Math.max(1, ...buckets);
    return { ok2xx, redir3xx, err4xx, err5xx, webhooks, total, buckets, maxBucket };
  }, [entries]);

  const recent5xx = useMemo(
    () => entries.filter((e) => e.status >= 500).slice(0, 3),
    [entries],
  );

  const unsharedServices = useMemo(() => {
    const activeTargets = new Set(tunnels.map((t) => t.local_target.toLowerCase()));
    return services
      .filter((s) => !activeTargets.has(s.target_url.toLowerCase()))
      .slice(0, 6);
  }, [services, tunnels]);

  const firstName = profileSnapshot?.whoami?.email?.split("@")[0];
  const hasAttention = paused.length > 0 || recent5xx.length > 0;

  return (
    <div className="flex flex-col gap-5 pb-6">
      <PageHeader
        title={firstName ? `${getGreeting()}, ${firstName}` : getGreeting()}
        description={
          profileSnapshot
            ? `${profileSnapshot.profile.name} (${profileSnapshot.profile.edition}) · ${profileSnapshot.profile.server_url}`
            : "Live tunnels, traffic analytics, and discovered localhost services shared across CLI, Tray & MCP."
        }
        actions={
          <div className="flex items-center gap-2">
            <Button
              variant="outline"
              size="icon"
              aria-label="Refresh overview"
              onClick={onRefresh}
            >
              <ArrowClockwiseIcon className="size-4" />
            </Button>
            <Button variant="outline" onClick={onShareFolder}>
              <FolderSimplePlusIcon className="size-4" />
              Share Folder
            </Button>
            <Button onClick={() => onQuickShare()}>
              <PlusIcon className="size-4" />
              New Tunnel
            </Button>
          </div>
        }
      />

      {showCliPrompt && (
        <AlertBanner
          variant="info"
          title={
            cliStatus.state === "outdated"
              ? "Bundled `telpora` CLI symlink is outdated"
              : "Install `telpora` CLI in your PATH"
          }
          description="Install the bundled CLI sidecar in one click so terminal tunnels sync live with Desktop and the Menu Bar Tray."
          action={
            <Button size="sm" onClick={onInstallCli}>
              <TerminalWindowIcon className="size-4" />
              Install CLI
            </Button>
          }
        />
      )}

      {/* Row 1: 4 Clickable Soft-Elevated KPI Cards */}
      <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 xl:grid-cols-4">
        <button
          type="button"
          onClick={() => onNavigate("tunnels")}
          className="group rounded-2xl border border-border/50 bg-card p-4 text-left transition-colors hover:border-border hover:bg-card/80"
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-medium text-muted-foreground">Active Tunnels</span>
            <span className="flex size-7 items-center justify-center rounded-lg bg-foreground/[0.06] text-foreground">
              <PlugsConnectedIcon size={15} weight="duotone" />
            </span>
          </div>
          <div className="mt-2.5 flex items-baseline gap-2">
            <span className="text-2xl font-semibold tracking-tight text-foreground tabular-nums">
              {tunnels.length}
            </span>
            {health?.ok && (
              <span className="font-mono text-[11px] text-success">
                up {formatUptime(health.uptime_secs)}
              </span>
            )}
          </div>
          <p className="mt-1.5 text-[11px] text-muted-foreground">
            {tunnels.length === 0
              ? "No active tunnels yet"
              : `${tunnelBreakdown.http} HTTP · ${tunnelBreakdown.tcp} TCP · ${tunnelBreakdown.stat} Static`}
          </p>
        </button>

        <button
          type="button"
          onClick={() => onNavigate("inspector")}
          className="group rounded-2xl border border-border/50 bg-card p-4 text-left transition-colors hover:border-border hover:bg-card/80"
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-medium text-muted-foreground">Captured Traffic</span>
            <span className="flex size-7 items-center justify-center rounded-lg bg-foreground/[0.06] text-foreground">
              <GlobeIcon size={15} weight="duotone" />
            </span>
          </div>
          <div className="mt-2.5 flex items-baseline gap-2">
            <span className="text-2xl font-semibold tracking-tight text-foreground tabular-nums">
              {stats?.total_entries ?? entries.length}
            </span>
            {stats && stats.avg_duration_ms > 0 && (
              <span className="font-mono text-[11px] text-muted-foreground">
                avg {formatDuration(stats.avg_duration_ms)}
              </span>
            )}
          </div>
          <p className="mt-1.5 text-[11px] text-muted-foreground">
            {analytics.webhooks} webhooks · {stats?.ws_entries ?? 0} WS · {stats?.sse_entries ?? 0} SSE
          </p>
        </button>

        <button
          type="button"
          onClick={() => onNavigate("inspector")}
          className="group rounded-2xl border border-border/50 bg-card p-4 text-left transition-colors hover:border-border hover:bg-card/80"
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-medium text-muted-foreground">Error Rate</span>
            <span
              className={`flex size-7 items-center justify-center rounded-lg ${
                analytics.err5xx > 0
                  ? "bg-destructive/15 text-destructive"
                  : "bg-foreground/[0.06] text-foreground"
              }`}
            >
              <ShieldWarningIcon size={15} weight="duotone" />
            </span>
          </div>
          <div className="mt-2.5 flex items-baseline gap-2">
            <span className="text-2xl font-semibold tracking-tight text-foreground tabular-nums">
              {analytics.err5xx}
            </span>
            <span className="text-xs text-muted-foreground">5xx</span>
          </div>
          <p className="mt-1.5 text-[11px] text-muted-foreground">
            {analytics.err4xx} client 4xx · {stats?.mocked_entries ?? 0} mocked locally
          </p>
        </button>

        <button
          type="button"
          onClick={() => onNavigate("intercept")}
          className="group rounded-2xl border border-border/50 bg-card p-4 text-left transition-colors hover:border-border hover:bg-card/80"
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-medium text-muted-foreground">Intercept Queue</span>
            <span
              className={`flex size-7 items-center justify-center rounded-lg ${
                paused.length > 0
                  ? "bg-warning/15 text-warning"
                  : "bg-foreground/[0.06] text-foreground"
              }`}
            >
              <PauseCircleIcon size={15} weight="duotone" />
            </span>
          </div>
          <div className="mt-2.5 flex items-baseline gap-2">
            <span className="text-2xl font-semibold tracking-tight text-foreground tabular-nums">
              {paused.length}
            </span>
            <span className="text-xs text-muted-foreground">paused</span>
          </div>
          <p className="mt-1.5 text-[11px] text-muted-foreground">
            {paused.length > 0
              ? "Click to inspect & resolve live requests"
              : "Breakpoints & local mocks ready"}
          </p>
        </button>
      </div>

      {/* Row 2: Live Traffic Sparkline + Needs Attention */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-[1.4fr_1fr]">
        <section className="rounded-2xl border border-border/50 bg-card p-4">
          <div className="flex items-center justify-between gap-2">
            <div>
              <h2 className="text-sm font-semibold text-foreground">Live Traffic Activity</h2>
              <p className="text-xs text-muted-foreground">
                Request volume &amp; HTTP status distribution across active tunnels
              </p>
            </div>
            <Button size="xs" variant="ghost" onClick={() => onNavigate("inspector")}>
              Inspector
              <ArrowRightIcon className="size-3.5" />
            </Button>
          </div>

          {/* 12-Bucket Sparkline */}
          <div className="mt-4 flex h-20 items-end gap-1.5">
            {analytics.buckets.map((count, idx) => {
              const pct = Math.max(8, Math.round((count / analytics.maxBucket) * 100));
              return (
                <div
                  key={idx}
                  title={`${count} request(s)`}
                  className="flex flex-1 flex-col items-center justify-end"
                >
                  <div
                    style={{ height: `${pct}%` }}
                    className={`w-full rounded-t-md transition-all ${
                      count > 0 ? "bg-brand-accent/80" : "bg-foreground/[0.06]"
                    }`}
                  />
                </div>
              );
            })}
          </div>

          {/* Status Distribution Bar */}
          <div className="mt-4 space-y-2">
            <div className="flex h-2 w-full overflow-hidden rounded-full bg-foreground/[0.06]">
              {analytics.total > 0 && (
                <>
                  <div
                    style={{ width: `${(analytics.ok2xx / analytics.total) * 100}%` }}
                    className="bg-success"
                  />
                  <div
                    style={{ width: `${(analytics.redir3xx / analytics.total) * 100}%` }}
                    className="bg-sky-500"
                  />
                  <div
                    style={{ width: `${(analytics.err4xx / analytics.total) * 100}%` }}
                    className="bg-warning"
                  />
                  <div
                    style={{ width: `${(analytics.err5xx / analytics.total) * 100}%` }}
                    className="bg-destructive"
                  />
                </>
              )}
            </div>
            <div className="flex flex-wrap items-center gap-4 font-mono text-[11px] text-muted-foreground tabular-nums">
              <span className="flex items-center gap-1.5">
                <span className="size-2 rounded-full bg-success" /> 2xx: {analytics.ok2xx}
              </span>
              <span className="flex items-center gap-1.5">
                <span className="size-2 rounded-full bg-sky-500" /> 3xx: {analytics.redir3xx}
              </span>
              <span className="flex items-center gap-1.5">
                <span className="size-2 rounded-full bg-warning" /> 4xx: {analytics.err4xx}
              </span>
              <span className="flex items-center gap-1.5">
                <span className="size-2 rounded-full bg-destructive" /> 5xx: {analytics.err5xx}
              </span>
            </div>
          </div>
        </section>

        {/* Needs Attention / Discovered Local Services */}
        <section className="rounded-2xl border border-border/50 bg-card p-4">
          {hasAttention ? (
            <div className="space-y-3">
              <div className="flex items-center justify-between">
                <h2 className="text-sm font-semibold text-foreground">Needs Attention</h2>
                <Badge variant="destructive" className="font-mono text-[10px]">
                  {paused.length + recent5xx.length}
                </Badge>
              </div>
              <div className="space-y-2">
                {paused.slice(0, 2).map((p) => (
                  <div
                    key={p.id}
                    className="flex items-center justify-between gap-2 rounded-xl bg-warning/10 px-3 py-2 text-xs"
                  >
                    <div className="min-w-0">
                      <p className="truncate font-mono font-semibold text-foreground">
                        PAUSED {p.method} {p.path}
                      </p>
                      <p className="text-[11px] text-muted-foreground">{p.rule_name}</p>
                    </div>
                    <Button size="xs" variant="outline" onClick={() => onNavigate("intercept")}>
                      Resolve
                    </Button>
                  </div>
                ))}
                {recent5xx.map((e) => (
                  <div
                    key={e.id}
                    className="flex items-center justify-between gap-2 rounded-xl bg-destructive/10 px-3 py-2 text-xs"
                  >
                    <button
                      type="button"
                      onClick={() => onInspectEntry(e.id)}
                      className="min-w-0 flex-1 text-left"
                    >
                      <p className="truncate font-mono font-semibold text-foreground">
                        HTTP {e.status} · {e.method} {e.path}
                      </p>
                      <p className="text-[11px] text-muted-foreground">{e.scope_key}</p>
                    </button>
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      title="Replay request"
                      onClick={() =>
                        void ipc
                          .replayInspectorEntry(e.id)
                          .then((res) => toast.success(`Replayed → HTTP ${res.status}`))
                          .catch((err) => toast.error(String(err)))
                      }
                    >
                      <ArrowCounterClockwiseIcon className="size-3.5" />
                    </Button>
                  </div>
                ))}
              </div>
            </div>
          ) : (
            <div className="space-y-3">
              <div className="flex items-center justify-between">
                <div>
                  <h2 className="text-sm font-semibold text-foreground">Local Dev Services</h2>
                  <p className="text-xs text-muted-foreground">
                    Unshared localhost ports, Herd/Valet &amp; Docker apps
                  </p>
                </div>
                <Button size="xs" variant="ghost" onClick={() => onQuickShare()}>
                  Custom
                </Button>
              </div>
              {unsharedServices.length === 0 ? (
                <p className="py-6 text-center text-xs text-muted-foreground">
                  No unshared local dev servers detected right now.
                </p>
              ) : (
                <div className="space-y-1.5">
                  {unsharedServices.map((svc) => (
                    <div
                      key={svc.id}
                      className="flex items-center justify-between gap-2 rounded-xl bg-background/60 px-3 py-2"
                    >
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="truncate text-xs font-medium text-foreground">
                            {svc.name}
                          </span>
                          <Badge variant="secondary" className="font-mono text-[9.5px]">
                            {svc.source}
                          </Badge>
                        </div>
                        <p className="truncate font-mono text-[11px] text-muted-foreground">
                          {svc.target_url}
                        </p>
                      </div>
                      <Button
                        size="xs"
                        variant="outline"
                        onClick={() => onQuickShare(svc.target_url)}
                      >
                        <LightningIcon className="size-3" />
                        Share
                      </Button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </section>
      </div>

      {/* Row 3: Active Tunnels */}
      <section className="rounded-2xl border border-border/50 bg-card p-4">
        <div className="mb-3 flex items-center justify-between">
          <div>
            <h2 className="text-sm font-semibold text-foreground">Active Tunnels</h2>
            <p className="text-xs text-muted-foreground">
              Simultaneous multi-profile tunnels managed live
            </p>
          </div>
          <Button size="xs" variant="ghost" onClick={() => onNavigate("tunnels")}>
            View all
            <ArrowRightIcon className="size-3.5" />
          </Button>
        </div>

        {tunnels.length === 0 ? (
          <EmptyState
            icon={<PlugsConnectedIcon className="size-6" />}
            title="No active tunnels"
            description="Click New Tunnel, drop a folder onto the Menu Bar Tray, or run `telpora share 3000` in your terminal."
            action={
              <Button onClick={() => onQuickShare()}>
                <LightningIcon className="size-4" />
                Start First Tunnel
              </Button>
            }
          />
        ) : (
          <div className="divide-y divide-border/60 rounded-xl bg-background/50">
            {tunnels.slice(0, 6).map((t) => {
              const primaryUrl = t.public_urls[0] ?? "";
              return (
                <div
                  key={t.id}
                  className="flex flex-wrap items-center justify-between gap-3 px-4 py-3"
                >
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <button
                        type="button"
                        onClick={() => onOpenTunnel(t.id)}
                        className="text-sm font-semibold text-foreground hover:underline"
                      >
                        {t.name}
                      </button>
                      <StatusBadge
                        status={t.status === "connected" ? "active" : "pending"}
                        label={t.status}
                      />
                      <Badge variant="outline" className="font-mono text-[10px]">
                        {t.profile} · {t.kind}
                      </Badge>
                      {t.origin === "mcp" && (
                        <Badge variant="secondary" className="gap-1 text-[10px]">
                          <RobotIcon className="size-3" />
                          MCP
                        </Badge>
                      )}
                    </div>
                    <div className="flex flex-wrap items-center gap-2 font-mono text-xs text-muted-foreground">
                      <span className="truncate text-foreground">{primaryUrl || "connecting…"}</span>
                      <span>→</span>
                      <span className="truncate">{t.local_target}</span>
                    </div>
                  </div>

                  <div className="flex items-center gap-1">
                    {primaryUrl && <CopyButton value={primaryUrl} />}
                    {primaryUrl && (
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        title="Open in browser"
                        onClick={() => void openExternalUrl(primaryUrl)}
                      >
                        <ArrowSquareOutIcon className="size-3.5" />
                      </Button>
                    )}
                    {primaryUrl && (
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        title="Show QR code"
                        onClick={() => onShowQr(primaryUrl, t.name)}
                      >
                        <QrCodeIcon className="size-3.5" />
                      </Button>
                    )}
                    <Button size="xs" variant="ghost" onClick={() => onOpenTunnel(t.id)}>
                      Workspace
                    </Button>
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      title="Stop tunnel"
                      onClick={() => onStopTunnel(t.id)}
                    >
                      <StopIcon className="size-3.5 text-destructive" />
                    </Button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}
