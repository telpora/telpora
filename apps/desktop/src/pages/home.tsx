import { useState } from "react";
import {
  ArrowSquareOutIcon,
  FolderOpenIcon,
  GlobeIcon,
  LightningIcon,
  PlugsConnectedIcon,
  QrCodeIcon,
  SlidersHorizontalIcon,
  StopCircleIcon,
  WarningCircleIcon,
  WaveformIcon,
} from "@phosphor-icons/react";
import type {
  DiscoveredService,
  Edition,
  ManagedTunnel,
  PausedRequest,
  ProfileSnapshot,
  TrafficStats,
} from "@telpora/shared";
import { Button, CopyButton, cn, toast } from "@telpora/ui";
import { ipc, openExternalUrl, pickFolderDialog } from "../lib/ipc";
import { isWindows } from "../lib/platform";

export interface HomePageProps {
  snapshot: ProfileSnapshot | null;
  edition: Edition;
  tunnels: ManagedTunnel[];
  services: DiscoveredService[];
  stats: TrafficStats | null;
  pausedRequests: PausedRequest[];
  onRefreshServices: () => void;
  onOpenDrawer: (mode: "http" | "static" | "tcp", target?: string) => void;
  onSelectTunnel: (tunnelId: string) => void;
  onInspectTunnel: (scopeKey: string) => void;
  onOpenPaused: () => void;
  onShowQr: (url: string, label: string) => void;
  onStopTunnel: (id: string) => Promise<void>;
  onTunnelStarted: (tunnel: ManagedTunnel) => void;
}

export function HomePage({
  snapshot,
  tunnels,
  services,
  stats,
  pausedRequests,
  onRefreshServices,
  onOpenDrawer,
  onSelectTunnel,
  onInspectTunnel,
  onOpenPaused,
  onShowQr,
  onStopTunnel,
  onTunnelStarted,
}: HomePageProps) {
  const [mode, setMode] = useState<"http" | "static" | "tcp">("http");
  const [target, setTarget] = useState("3000");
  const [starting, setStarting] = useState(false);
  const [exposingId, setExposingId] = useState<string | null>(null);

  const isOffline = snapshot?.auth_state === "offline";
  const has5xx = (stats?.errors_5xx ?? 0) > 0;
  const hasPaused = pausedRequests.length > 0;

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
        tunnel = await ipc.startTcpTunnel({ target: clean });
      } else if (mode === "static") {
        tunnel = await ipc.startStaticFolderTunnel({ folder_path: clean, spa: true });
      } else {
        tunnel = await ipc.startHttpTunnel({ target: clean });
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

  const handleExposeService = async (svc: DiscoveredService) => {
    setExposingId(svc.id);
    try {
      const targetUrl = svc.port ? `127.0.0.1:${svc.port}` : svc.target_url;
      const tunnel = await ipc.startHttpTunnel({
        name: svc.name.toLowerCase().replace(/[^a-z0-9-]+/g, "-"),
        target: targetUrl,
      });
      toast.success(`Exposed ${svc.name} -> ${tunnel.public_urls[0] ?? ""}`);
      onTunnelStarted(tunnel);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setExposingId(null);
    }
  };

  const isServiceTunneled = (svc: DiscoveredService) =>
    tunnels.some(
      (t) =>
        (svc.port != null &&
          (t.local_target.endsWith(`:${svc.port}`) || t.local_target === String(svc.port))) ||
        t.local_target === svc.target_url,
    );

  return (
    <div className="telpora-view-enter flex-1 overflow-y-auto px-6 py-6">
      <div className="mx-auto max-w-[920px] space-y-7">
        {/* Attention-only strip — completely hidden when healthy */}
        {isOffline || hasPaused || has5xx ? (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-warning/30 bg-warning/10 px-3.5 py-2.5 text-xs">
            <div className="flex items-center gap-2 text-foreground">
              <WarningCircleIcon size={15} weight="duotone" className="shrink-0 text-warning" />
              <span>
                {isOffline
                  ? "Control plane unreachable — working offline. Active local tunnels continue running."
                  : hasPaused
                    ? `${pausedRequests.length} request${pausedRequests.length === 1 ? "" : "s"} paused on a breakpoint.`
                    : `${stats?.errors_5xx} upstream 5xx response${stats?.errors_5xx === 1 ? "" : "s"} captured.`}
              </span>
            </div>
            {hasPaused ? (
              <Button size="sm" variant="outline" onClick={onOpenPaused}>
                Review Paused
              </Button>
            ) : null}
          </div>
        ) : null}

        {/* Inline Quick-Expose Command Bar */}
        <section className="space-y-2.5">
          <div className="flex items-center justify-between">
            <h1 className="text-[15px] font-semibold tracking-tight text-foreground">
              Quick Expose
            </h1>
            <button
              type="button"
              onClick={() => onOpenDrawer(mode, target)}
              className="inline-flex items-center gap-1.5 text-xs text-muted-foreground transition-colors hover:text-foreground"
            >
              <SlidersHorizontalIcon size={13} />
              <span>Advanced options</span>
            </button>
          </div>

          <form
            onSubmit={(e) => void handleQuickExpose(e)}
            className="flex items-center gap-2 rounded-xl border border-border/70 bg-card p-1.5 shadow-xs focus-within:border-foreground/25"
          >
            <div className="flex shrink-0 items-center rounded-lg bg-muted/50 p-0.5">
              {(
                [
                  { id: "http", label: "HTTP", icon: GlobeIcon },
                  { id: "static", label: "Folder", icon: FolderOpenIcon },
                  { id: "tcp", label: "TCP", icon: PlugsConnectedIcon },
                ] as const
              ).map(({ id, label, icon: Icon }) => (
                <button
                  key={id}
                  type="button"
                  onClick={() => {
                    setMode(id);
                    if (id === "tcp" && target === "3000") setTarget("5432");
                    if (id === "http" && target === "5432") setTarget("3000");
                  }}
                  className={cn(
                    "flex items-center gap-1 rounded-md px-2.5 py-1.5 text-xs font-medium transition-colors",
                    mode === id
                      ? "bg-background text-foreground shadow-2xs"
                      : "text-muted-foreground hover:text-foreground",
                  )}
                >
                  <Icon size={13} weight={mode === id ? "duotone" : "regular"} />
                  <span>{label}</span>
                </button>
              ))}
            </div>

            <input
              type="text"
              value={target}
              onChange={(e) => setTarget(e.target.value)}
              placeholder={
                mode === "static"
                  ? isWindows
                    ? "C:\\path\\to\\folder"
                    : "/path/to/folder"
                  : mode === "tcp"
                    ? "5432 or 127.0.0.1:5432"
                    : "3000 or http://localhost:8000"
              }
              className="h-8 min-w-0 flex-1 bg-transparent px-2 font-mono text-[13px] text-foreground placeholder:text-muted-foreground/50 focus:outline-none"
            />

            {mode === "static" ? (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() => void handlePickFolder()}
              >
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
          </form>
        </section>

        {/* Active Tunnels Snapshot */}
        {tunnels.length > 0 ? (
          <section className="space-y-2.5">
            <div className="flex items-center justify-between">
              <h2 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
                Active Tunnels
              </h2>
              <span className="font-mono text-[11px] text-muted-foreground tabular-nums">
                {tunnels.length} live
              </span>
            </div>

            <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
              {tunnels.map((tunnel) => {
                const primaryUrl = tunnel.public_urls[0] ?? "";
                const isLive = tunnel.status === "connected";
                return (
                  <div
                    key={tunnel.id}
                    className="group flex items-center justify-between gap-3 px-3.5 py-2.5 transition-colors hover:bg-foreground/[0.025]"
                  >
                    <button
                      type="button"
                      onClick={() => onSelectTunnel(tunnel.id)}
                      className="flex min-w-0 flex-1 items-center gap-3 text-left"
                    >
                      <span
                        className={cn(
                          "size-2 shrink-0 rounded-full",
                          isLive
                            ? "bg-success"
                            : tunnel.status === "reconnecting"
                              ? "bg-warning"
                              : "bg-muted-foreground/40",
                        )}
                      />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-[13px] font-medium text-foreground">
                            {tunnel.name}
                          </span>
                          <span className="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground uppercase">
                            {tunnel.kind}
                          </span>
                          {tunnel.origin === "mcp" ? (
                            <span className="rounded bg-brand-accent-soft px-1.5 py-0.5 font-mono text-[10px] font-medium text-foreground">
                              MCP
                            </span>
                          ) : null}
                        </div>
                        <div className="mt-0.5 flex items-center gap-2 truncate font-mono text-[11.5px] text-muted-foreground">
                          <span className="truncate text-foreground/80">
                            {primaryUrl || tunnel.local_target}
                          </span>
                          {primaryUrl ? (
                            <>
                              <span className="text-muted-foreground/40">→</span>
                              <span className="truncate">{tunnel.local_target}</span>
                            </>
                          ) : null}
                        </div>
                      </div>
                    </button>

                    <div className="flex shrink-0 items-center gap-1">
                      {primaryUrl ? (
                        <>
                          <CopyButton value={primaryUrl} size="icon-xs" />
                          {primaryUrl.startsWith("http") ? (
                            <button
                              type="button"
                              title="Open in browser"
                              onClick={() => void openExternalUrl(primaryUrl)}
                              className="flex size-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
                            >
                              <ArrowSquareOutIcon size={14} />
                            </button>
                          ) : null}
                          <button
                            type="button"
                            title="QR Code"
                            onClick={() => onShowQr(primaryUrl, tunnel.name)}
                            className="flex size-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
                          >
                            <QrCodeIcon size={14} />
                          </button>
                        </>
                      ) : null}
                      {tunnel.kind !== "tcp" ? (
                        <button
                          type="button"
                          title="Inspect traffic"
                          onClick={() => onInspectTunnel(tunnel.scope_key)}
                          className="flex size-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
                        >
                          <WaveformIcon size={14} />
                        </button>
                      ) : null}
                      <button
                        type="button"
                        title="Stop tunnel"
                        onClick={() => void onStopTunnel(tunnel.id)}
                        className="flex size-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-destructive/10 hover:text-destructive"
                      >
                        <StopCircleIcon size={15} />
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          </section>
        ) : null}

        {/* Detected Local Services */}
        <section className="space-y-2.5">
          <div className="flex items-center justify-between">
            <h2 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
              Local Services
            </h2>
            <button
              type="button"
              onClick={onRefreshServices}
              className="text-xs text-muted-foreground transition-colors hover:text-foreground"
            >
              Scan again
            </button>
          </div>

          {services.length === 0 ? (
            <div className="rounded-xl border border-dashed border-border/60 px-4 py-8 text-center text-xs text-muted-foreground">
              No local dev servers detected right now. Start a server or enter any port above.
            </div>
          ) : (
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {services.slice(0, 8).map((svc) => {
                const running = isServiceTunneled(svc);
                return (
                  <div
                    key={svc.id}
                    className="flex items-center justify-between gap-3 rounded-xl border border-border/60 bg-card px-3.5 py-2.5 transition-colors hover:border-border"
                  >
                    <div className="min-w-0">
                      <div className="truncate text-[13px] font-medium text-foreground">
                        {svc.name}
                      </div>
                      <div className="mt-0.5 flex items-center gap-2 font-mono text-[11px] text-muted-foreground">
                        <span>{svc.port ? `:${svc.port}` : svc.target_url}</span>
                        {svc.source ? (
                          <span className="truncate text-muted-foreground/70">{svc.source}</span>
                        ) : null}
                      </div>
                    </div>
                    {running ? (
                      <span className="shrink-0 rounded-md bg-success/12 px-2 py-0.5 text-[11px] font-medium text-success">
                        Exposed
                      </span>
                    ) : (
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={exposingId === svc.id}
                        onClick={() => void handleExposeService(svc)}
                      >
                        {exposingId === svc.id ? "Starting…" : "Expose"}
                      </Button>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
