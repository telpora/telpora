import { useEffect, useState } from "react";
import {
  ArrowSquareOutIcon,
  LightningIcon,
  MagnifyingGlassIcon,
  PlugsConnectedIcon,
  QrCodeIcon,
  RobotIcon,
  StopIcon,
} from "@phosphor-icons/react";
import type { ManagedTunnel } from "@telpora/shared";
import {
  Badge,
  Button,
  Card,
  CardContent,
  ConfirmDialog,
  CopyButton,
  EmptyState,
  PageHeader,
  StatusBadge,
} from "@telpora/ui";
import { formatCountdown, formatUnixMs } from "../lib/format";
import { openExternalUrl } from "../lib/ipc";

interface TunnelsPageProps {
  tunnels: ManagedTunnel[];
  onQuickShare: () => void;
  onOpenTunnel: (id: string) => void;
  onInspectTunnel: (scopeKey: string) => void;
  onStopTunnel: (id: string) => void;
  onStopAll: () => void;
  onShowQr: (url: string, label: string) => void;
}

export function TunnelsPage({
  tunnels,
  onQuickShare,
  onOpenTunnel,
  onInspectTunnel,
  onStopTunnel,
  onStopAll,
  onShowQr,
}: TunnelsPageProps) {
  const [confirmStopAll, setConfirmStopAll] = useState(false);
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);

  return (
    <div className="space-y-6">
      <PageHeader
        title="Active Tunnels"
        description="Manage simultaneous HTTP, Static Folder, Stack, and TCP tunnels across all profiles."
        actions={
          <div className="flex items-center gap-2">
            {tunnels.length > 0 && (
              <Button variant="outline" onClick={() => setConfirmStopAll(true)}>
                <StopIcon className="size-4 text-destructive" />
                Stop All
              </Button>
            )}
            <Button onClick={onQuickShare}>
              <LightningIcon className="size-4" />
              New Tunnel
            </Button>
          </div>
        }
      />

      {tunnels.length === 0 ? (
        <Card>
          <CardContent className="py-12">
            <EmptyState
              icon={<PlugsConnectedIcon className="size-7" />}
              title="No active tunnels running"
              description="Click New Tunnel or run `telpora share 3000` from any terminal — active tunnels appear here automatically."
              action={
                <Button onClick={onQuickShare}>
                  <LightningIcon className="size-4" />
                  Share Local Service
                </Button>
              }
            />
          </CardContent>
        </Card>
      ) : (
        <div className="grid grid-cols-1 gap-4">
          {tunnels.map((t) => {
            const primaryUrl = t.public_urls[0] ?? "";
            const ttl = formatCountdown(t.expires_at_unix_ms, nowMs);
            return (
              <Card key={t.id}>
                <CardContent className="flex flex-wrap items-center justify-between gap-4 p-4">
                  <div className="min-w-0 flex-1 space-y-2">
                    <div className="flex flex-wrap items-center gap-2">
                      <button
                        type="button"
                        onClick={() => onOpenTunnel(t.id)}
                        className="text-base font-semibold text-foreground hover:underline"
                      >
                        {t.name}
                      </button>
                      <StatusBadge
                        status={
                          t.status === "connected"
                            ? "active"
                            : t.status === "error"
                              ? "error"
                              : "pending"
                        }
                        label={t.status}
                      />
                      <Badge variant="outline" className="font-mono text-[10px]">
                        {t.profile} ({t.edition})
                      </Badge>
                      <Badge variant="secondary" className="font-mono text-[10px] uppercase">
                        {t.kind}
                      </Badge>
                      {t.region && (
                        <Badge variant="outline" className="font-mono text-[10px]">
                          {t.region}
                        </Badge>
                      )}
                      {t.origin === "mcp" && (
                        <Badge variant="secondary" className="gap-1 text-[10px]">
                          <RobotIcon className="size-3" />
                          MCP{ttl ? ` · TTL ${ttl}` : ""}
                        </Badge>
                      )}
                    </div>

                    <div className="space-y-1">
                      {t.public_urls.map((url) => (
                        <div key={url} className="flex items-center gap-2 font-mono text-xs">
                          <span className="truncate font-medium text-foreground">{url}</span>
                          <CopyButton value={url} />
                          <button
                            type="button"
                            onClick={() => void openExternalUrl(url)}
                            className="text-muted-foreground hover:text-foreground"
                            title="Open in browser"
                          >
                            <ArrowSquareOutIcon className="size-3.5" />
                          </button>
                        </div>
                      ))}
                    </div>

                    <div className="flex flex-wrap items-center gap-3 font-mono text-[11px] text-muted-foreground">
                      <span>Target: {t.local_target}</span>
                      <span>Started: {formatUnixMs(t.started_at_unix_ms)}</span>
                      {t.path_routes.length > 0 && (
                        <span>Routes: {t.path_routes.join(", ")}</span>
                      )}
                    </div>
                  </div>

                  <div className="flex items-center gap-2">
                    {primaryUrl && (
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() => onShowQr(primaryUrl, t.name)}
                      >
                        <QrCodeIcon className="size-4" />
                        QR
                      </Button>
                    )}
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => onInspectTunnel(t.scope_key)}
                    >
                      <MagnifyingGlassIcon className="size-4" />
                      Traffic
                    </Button>
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => onOpenTunnel(t.id)}
                    >
                      Details
                    </Button>
                    <Button
                      size="sm"
                      variant="destructive"
                      onClick={() => onStopTunnel(t.id)}
                    >
                      <StopIcon className="size-4" />
                      Stop
                    </Button>
                  </div>
                </CardContent>
              </Card>
            );
          })}
        </div>
      )}

      <ConfirmDialog
        open={confirmStopAll}
        onOpenChange={setConfirmStopAll}
        title="Stop all active tunnels?"
        description="This immediately closes every active tunnel across CLI and Desktop."
        confirmLabel="Stop All Tunnels"
        variant="destructive"
        onConfirm={() => {
          setConfirmStopAll(false);
          onStopAll();
        }}
      />
    </div>
  );
}
