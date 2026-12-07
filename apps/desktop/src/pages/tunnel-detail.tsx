import {
  ArrowLeftIcon,
  ArrowSquareOutIcon,
  PauseIcon,
  PlayIcon,
  QrCodeIcon,
  RobotIcon,
  StopIcon,
} from "@phosphor-icons/react";
import type {
  AiCopilotConfig,
  CapturedExchange,
  ManagedTunnel,
  TrafficStats,
} from "@telpora/shared";
import {
  Badge,
  Button,
  CopyButton,
  EmptyState,
  StatusBadge,
  toast,
} from "@telpora/ui";
import { formatUnixMs } from "../lib/format";
import { ipc, openExternalUrl } from "../lib/ipc";
import { InspectorPage } from "./inspector";

interface TunnelDetailPageProps {
  tunnel: ManagedTunnel | null;
  entries: CapturedExchange[];
  stats: TrafficStats | null;
  pausedScopes: string[];
  aiConfig: AiCopilotConfig | null;
  onBack: () => void;
  onStop: (id: string) => void;
  onShowQr: (url: string, label: string) => void;
  onRefresh: () => void;
}

export function TunnelDetailPage({
  tunnel,
  entries,
  stats,
  pausedScopes,
  aiConfig,
  onBack,
  onStop,
  onShowQr,
  onRefresh,
}: TunnelDetailPageProps) {
  if (!tunnel) {
    return (
      <div className="space-y-4">
        <Button variant="ghost" size="sm" onClick={onBack}>
          <ArrowLeftIcon className="size-4" />
          Back to Tunnels
        </Button>
        <EmptyState
          title="Tunnel not found"
          description="This tunnel may have been stopped or disconnected."
        />
      </div>
    );
  }

  const primaryUrl = tunnel.public_urls[0] ?? "";
  const isPaused =
    pausedScopes.includes("*") || pausedScopes.includes(tunnel.scope_key);

  const togglePause = async () => {
    try {
      await ipc.setCapturePaused(tunnel.scope_key, !isPaused);
      onRefresh();
    } catch (err) {
      toast.error(String(err));
    }
  };

  return (
    <div className="flex h-[calc(100dvh-96px)] min-h-[540px] flex-col gap-3.5">
      {/* Compact Tunnel Workspace Header */}
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-border/50 bg-card px-4 py-3">
        <div className="flex min-w-0 items-center gap-3">
          <Button variant="ghost" size="icon-sm" onClick={onBack} title="Back to Tunnels">
            <ArrowLeftIcon className="size-4" />
          </Button>
          <div className="min-w-0 space-y-0.5">
            <div className="flex flex-wrap items-center gap-2">
              <h1 className="text-base font-semibold tracking-tight text-foreground">
                {tunnel.name}
              </h1>
              <StatusBadge
                status={tunnel.status === "connected" ? "active" : "pending"}
                label={tunnel.status}
              />
              <Badge variant="outline" className="font-mono text-[10px]">
                {tunnel.profile} · {tunnel.kind}
              </Badge>
              {tunnel.origin === "mcp" && (
                <Badge variant="secondary" className="gap-1 text-[10px]">
                  <RobotIcon className="size-3" /> MCP
                </Badge>
              )}
            </div>
            <div className="flex flex-wrap items-center gap-2 font-mono text-xs text-muted-foreground">
              <span className="truncate text-foreground">{primaryUrl || "connecting…"}</span>
              <span>→</span>
              <span className="truncate">{tunnel.local_target}</span>
              <span className="opacity-50">·</span>
              <span>started {formatUnixMs(tunnel.started_at_unix_ms)}</span>
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {primaryUrl && <CopyButton value={primaryUrl} />}
          {primaryUrl && (
            <Button
              size="sm"
              variant="outline"
              onClick={() => void openExternalUrl(primaryUrl)}
            >
              <ArrowSquareOutIcon className="size-3.5" />
              Open
            </Button>
          )}
          {primaryUrl && (
            <Button
              size="sm"
              variant="outline"
              onClick={() => onShowQr(primaryUrl, tunnel.name)}
            >
              <QrCodeIcon className="size-3.5" />
              QR
            </Button>
          )}
          <Button size="sm" variant="outline" onClick={() => void togglePause()}>
            {isPaused ? (
              <>
                <PlayIcon className="size-3.5" />
                Resume Capture
              </>
            ) : (
              <>
                <PauseIcon className="size-3.5" />
                Pause Capture
              </>
            )}
          </Button>
          <Button
            size="sm"
            variant="destructive"
            onClick={() => {
              onStop(tunnel.id);
              onBack();
            }}
          >
            <StopIcon className="size-3.5" />
            Stop
          </Button>
        </div>
      </div>

      {/* Embedded Scoped Live DevTools Inspector */}
      <div className="min-h-0 flex-1">
        <InspectorPage
          embedded
          entries={entries}
          stats={stats}
          pausedScopes={pausedScopes}
          aiConfig={aiConfig}
          initialScopeFilter={tunnel.scope_key}
          onRefresh={onRefresh}
        />
      </div>
    </div>
  );
}
