import * as React from "react";
import type { ActiveTunnel } from "@telpora/shared";
import {
  ActivityIcon,
  ArrowsClockwiseIcon,
  BroadcastIcon,
  PlugsConnectedIcon,
  PowerIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";
import {
  Badge,
  Button,
  CodeBlock,
  ConfirmDialog,
  CopyButton,
  EmptyState,
  MetricRow,
  OverviewCard,
  PageHeader,
  ProtocolBadge,
  ResourceList,
  ResourceListSkeleton,
  ResourceRow,
  SearchInput,
  SectionCard,
  SplitLayout,
  StatusDot,
  toast,
} from "@telpora/ui";
import { api, formatBytes, formatTimestamp, PanelApiError } from "../api";

export interface TunnelsPageProps {
  baseDomain: string;
}

export function TunnelsPage({ baseDomain }: TunnelsPageProps) {
  const [tunnels, setTunnels] = React.useState<ActiveTunnel[]>([]);
  const [loading, setLoading] = React.useState(true);
  const [search, setSearch] = React.useState("");
  const [disconnectTarget, setDisconnectTarget] = React.useState<ActiveTunnel | null>(null);
  const [busy, setBusy] = React.useState(false);

  const load = React.useCallback(async () => {
    setLoading(true);
    try {
      setTunnels(await api.listTunnels());
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to load tunnels.");
    } finally {
      setLoading(false);
    }
  }, []);

  React.useEffect(() => {
    void load();
  }, [load]);

  const handleDisconnect = async () => {
    if (!disconnectTarget) return;
    setBusy(true);
    try {
      await api.disconnectTunnel(disconnectTarget.session_id);
      toast.success("Tunnel disconnected.");
      setDisconnectTarget(null);
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to disconnect.");
    } finally {
      setBusy(false);
    }
  };

  const totalRoutes = tunnels.reduce((sum, t) => sum + t.routes.length, 0);
  const totalRequests = tunnels.reduce((sum, t) => sum + t.requests, 0);
  const totalBytes = tunnels.reduce((sum, t) => sum + t.bytes_in + t.bytes_out, 0);

  const filtered = tunnels.filter((t) => {
    if (!search.trim()) return true;
    const q = search.toLowerCase();
    return (
      t.token_name.toLowerCase().includes(q) ||
      t.client_ip.includes(q) ||
      t.session_id.toLowerCase().includes(q) ||
      t.routes.some(
        (r) =>
          (r.host ?? "").toLowerCase().includes(q) ||
          r.target.toLowerCase().includes(q),
      )
    );
  });

  return (
    <div className="space-y-6">
      <PageHeader
        title="Active Tunnels"
        description="Live HTTP, WebSocket, SSE, and TCP sessions connected to your personal server."
        actions={
          <Button variant="outline" size="sm" onClick={() => void load()}>
            <ArrowsClockwiseIcon size={15} />
            Refresh
          </Button>
        }
      />

      <SplitLayout
        asideWidth="sm"
        aside={
          <>
            <OverviewCard
              icon={<ActivityIcon weight="duotone" />}
              title="Server Telemetry"
            >
              <MetricRow
                icon={<PlugsConnectedIcon />}
                iconTone={tunnels.length > 0 ? "success" : "neutral"}
                label="Live Sessions"
                value={tunnels.length}
              />
              <MetricRow
                icon={<BroadcastIcon />}
                iconTone="accent"
                label="Active Routes"
                value={totalRoutes}
              />
              <MetricRow
                icon={<ActivityIcon />}
                label="Requests Served"
                value={totalRequests.toLocaleString()}
              />
              <MetricRow
                label="Transfer Volume"
                value={formatBytes(totalBytes)}
                mono
              />
            </OverviewCard>

            <SectionCard
              icon={<TerminalWindowIcon weight="duotone" />}
              title="Quick Start"
              description={`Expose a local port through ${baseDomain}.`}
            >
              <CodeBlock code="telpora http 3000" />
            </SectionCard>
          </>
        }
      >
        {tunnels.length > 0 ? (
          <SearchInput
            value={search}
            onChange={setSearch}
            placeholder="Filter sessions by token, route, or IP…"
            wrapperClassName="w-full sm:w-80"
          />
        ) : null}

        <SectionCard
          flush
          title="Live Sessions"
          badge={
            <Badge variant="secondary" className="font-mono text-[11px]">
              {tunnels.length}
            </Badge>
          }
        >
          {loading ? (
            <div className="p-4">
              <ResourceListSkeleton rows={3} />
            </div>
          ) : (
            <ResourceList
              contained={false}
              emptyState={
                search.trim() ? (
                  <EmptyState
                    filtered
                    title="No matching tunnels"
                    description="Try clearing your search filter."
                    action={
                      <Button size="sm" variant="outline" onClick={() => setSearch("")}>
                        Clear filter
                      </Button>
                    }
                  />
                ) : (
                  <EmptyState
                    illustrationName="tunnels"
                    title="No active tunnels"
                    description={
                      <>
                        Start a tunnel from your CLI with{" "}
                        <code className="font-mono text-text-heading">telpora http 3000</code> to
                        see live routes and traffic here.
                      </>
                    }
                  />
                )
              }
            >
              {filtered.map((session) => (
                <ResourceRow
                  key={session.session_id}
                  leading={<StatusDot status="active" pulse />}
                  title={<span>{session.token_name}</span>}
                  subtitle={
                    <div className="space-y-2 pt-0.5">
                      <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 font-mono text-xs text-text-muted">
                        <span>{session.client_ip}</span>
                        <span>·</span>
                        <span>{formatTimestamp(session.connected_at)}</span>
                      </div>
                      {session.routes.length > 0 ? (
                        <div className="flex flex-col gap-1.5">
                          {session.routes.map((route) => {
                            const addr =
                              route.kind === "tcp"
                                ? `tcp://${baseDomain}:${route.port ?? "?"}`
                                : `https://${route.host ?? "?"}`;
                            return (
                              <div
                                key={route.id}
                                className="inline-flex w-fit max-w-full items-center gap-2 rounded-lg bg-card-nested px-2.5 py-1 font-mono text-xs"
                              >
                                <ProtocolBadge protocol={route.kind} />
                                <span className="truncate text-text-heading">{addr}</span>
                                <span className="text-text-muted">→ {route.target}</span>
                                <CopyButton value={addr} />
                              </div>
                            );
                          })}
                        </div>
                      ) : null}
                    </div>
                  }
                  meta={
                    <div className="text-right font-mono text-xs tabular-nums">
                      <div className="font-medium text-text-heading">
                        {session.requests.toLocaleString()} req
                      </div>
                      <div className="text-text-muted">
                        {formatBytes(session.bytes_in + session.bytes_out)}
                      </div>
                    </div>
                  }
                  actions={
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => setDisconnectTarget(session)}
                    >
                      <PowerIcon size={14} />
                      Disconnect
                    </Button>
                  }
                />
              ))}
            </ResourceList>
          )}
        </SectionCard>
      </SplitLayout>

      <ConfirmDialog
        open={Boolean(disconnectTarget)}
        onOpenChange={(open) => {
          if (!open) setDisconnectTarget(null);
        }}
        title="Disconnect tunnel session?"
        description={
          disconnectTarget
            ? `This immediately disconnects ${disconnectTarget.token_name}.`
            : undefined
        }
        confirmLabel="Disconnect"
        loading={busy}
        onConfirm={handleDisconnect}
      />
    </div>
  );
}
