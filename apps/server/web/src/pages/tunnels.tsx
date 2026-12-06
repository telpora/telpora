import * as React from "react";
import type { ActiveTunnel } from "@telpora/shared";
import {
  ArrowsClockwiseIcon,
  BroadcastIcon,
  PlugsConnectedIcon,
  PowerIcon,
} from "@phosphor-icons/react";
import {
  Button,
  ConfirmDialog,
  CopyButton,
  DataTable,
  type DataTableColumn,
  EmptyState,
  PageHeader,
  StatCard,
  StatusBadge,
  toast,
} from "@telpora/ui";
import { api, formatBytes, formatTimestamp, PanelApiError } from "../api";

export function TunnelsPage() {
  const [tunnels, setTunnels] = React.useState<ActiveTunnel[]>([]);
  const [loading, setLoading] = React.useState(true);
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

  const columns: DataTableColumn<ActiveTunnel, unknown>[] = [
    {
      accessorKey: "token_name",
      header: "Session",
      cell: ({ row }) => (
        <div className="space-y-0.5">
          <div className="flex items-center gap-2">
            <StatusBadge status="active" label="Live" pulse />
            <span className="font-medium">{row.original.token_name}</span>
          </div>
          <div className="font-mono text-xs text-muted-foreground">
            {row.original.session_id.slice(0, 8)} · {row.original.client_ip} · v
            {row.original.client_version}
          </div>
        </div>
      ),
    },
    {
      id: "routes",
      header: "Public Routes",
      enableSorting: false,
      cell: ({ row }) => (
        <div className="flex flex-col gap-1">
          {row.original.routes.map((route) => {
            const addr =
              route.kind === "tcp"
                ? `tcp://:${route.port ?? "?"}`
                : `https://${route.host ?? "?"}`;
            return (
              <div key={route.id} className="flex items-center gap-1.5 font-mono text-xs">
                <span>{addr}</span>
                <span className="text-muted-foreground">→ {route.target}</span>
                <CopyButton value={addr} />
              </div>
            );
          })}
        </div>
      ),
    },
    {
      accessorKey: "requests",
      header: "Traffic",
      cell: ({ row }) => (
        <div className="text-xs">
          <div className="font-medium">{row.original.requests.toLocaleString()} req</div>
          <div className="text-muted-foreground">
            {formatBytes(row.original.bytes_in + row.original.bytes_out)}
          </div>
        </div>
      ),
    },
    {
      accessorKey: "connected_at",
      header: "Connected",
      cell: ({ row }) => (
        <span className="text-xs text-muted-foreground">
          {formatTimestamp(row.original.connected_at)}
        </span>
      ),
    },
    {
      id: "actions",
      header: "",
      enableSorting: false,
      cell: ({ row }) => (
        <div className="flex justify-end">
          <Button
            variant="ghost"
            size="sm"
            onClick={() => setDisconnectTarget(row.original)}
          >
            <PowerIcon size={15} />
            Disconnect
          </Button>
        </div>
      ),
    },
  ];

  return (
    <div className="space-y-6">
      <PageHeader
        title="Active Tunnels"
        description="Live HTTP, WebSocket, SSE, and TCP sessions connected to this server."
        actions={
          <Button variant="outline" size="sm" onClick={() => void load()}>
            <ArrowsClockwiseIcon size={15} />
            Refresh
          </Button>
        }
      />

      <div className="grid gap-3 sm:grid-cols-3">
        <StatCard
          label="Connected Sessions"
          value={tunnels.length}
          icon={<PlugsConnectedIcon size={18} weight="duotone" />}
        />
        <StatCard
          label="Active Routes"
          value={totalRoutes}
          icon={<BroadcastIcon size={18} weight="duotone" />}
        />
        <StatCard
          label="Session Traffic"
          value={formatBytes(totalBytes)}
          hint={`${totalRequests.toLocaleString()} total requests`}
        />
      </div>

      <DataTable
        data={tunnels}
        columns={columns}
        loading={loading}
        searchable
        searchPlaceholder="Filter tunnels..."
        getRowId={(r) => r.session_id}
        emptyState={
          <EmptyState
            icon={<PlugsConnectedIcon size={22} weight="duotone" />}
            title="No active tunnels"
            description="Start a tunnel from your CLI with `telpora http 3000` to see it live here."
          />
        }
      />

      <ConfirmDialog
        open={Boolean(disconnectTarget)}
        onOpenChange={(open) => {
          if (!open) setDisconnectTarget(null);
        }}
        title="Disconnect tunnel session?"
        description={
          disconnectTarget
            ? `This immediately closes session ${disconnectTarget.session_id.slice(0, 8)} (${disconnectTarget.token_name}).`
            : undefined
        }
        confirmLabel="Disconnect"
        loading={busy}
        onConfirm={handleDisconnect}
      />
    </div>
  );
}
