import * as React from "react";
import {
  GlobeHemisphereWestIcon,
  PlugsConnectedIcon,
  PlusIcon,
  StopCircleIcon,
} from "@phosphor-icons/react";
import {
  Badge,
  Button,
  ConfirmDialog,
  CopyButton,
  DataTable,
  EmptyState,
  Form,
  Modal,
  PageHeader,
  PortInput,
  SelectInput,
  StatCard,
  StatusBadge,
  SubmitButton,
  TextInput,
  toast,
  type DataTableColumn,
} from "@telpora/ui";
import {
  startTunnel,
  stopTunnel,
  type LocalTunnel,
  type ProfileSnapshot,
} from "../lib/ipc";

interface TunnelsPageProps {
  snapshot: ProfileSnapshot;
  tunnels: LocalTunnel[];
  onRefresh: () => Promise<void>;
}

const PROTOCOL_OPTIONS = [
  { value: "http", label: "HTTP / HTTPS" },
  { value: "tcp", label: "Raw TCP" },
];

const REGION_OPTIONS = [
  { value: "auto", label: "Auto (lowest RTT)" },
  { value: "iad", label: "US East (iad)" },
  { value: "fra", label: "Europe (fra)" },
  { value: "sin", label: "Asia Pacific (sin)" },
];

export function TunnelsPage({ snapshot, tunnels, onRefresh }: TunnelsPageProps) {
  const [createOpen, setCreateOpen] = React.useState(false);
  const [stopping, setStopping] = React.useState<LocalTunnel | null>(null);
  const [submitting, setSubmitting] = React.useState(false);
  const [protocol, setProtocol] = React.useState("http");
  const [localPort, setLocalPort] = React.useState<number | "">(3000);
  const [subdomain, setSubdomain] = React.useState("");
  const [region, setRegion] = React.useState(
    snapshot.profile.default_region ?? "auto",
  );
  const [errors, setErrors] = React.useState<Record<string, string | undefined>>({});

  const isCloud = snapshot.capabilities.edition === "cloud";

  const handleStart = async () => {
    if (localPort === "" || localPort < 1 || localPort > 65535) {
      setErrors({ local_port: "Enter a valid localhost port (1-65535)." });
      return;
    }
    setErrors({});
    setSubmitting(true);
    try {
      const created = await startTunnel({
        protocol,
        local_port: localPort,
        subdomain: subdomain.trim() || null,
        region: isCloud ? region : null,
      });
      toast.success(`Tunnel active at ${created.public_url}`);
      setCreateOpen(false);
      setSubdomain("");
      await onRefresh();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to open tunnel");
    } finally {
      setSubmitting(false);
    }
  };

  const handleStop = async () => {
    if (!stopping) return;
    setSubmitting(true);
    try {
      await stopTunnel(stopping.id);
      toast.success(`Stopped ${stopping.public_url}`);
      setStopping(null);
      await onRefresh();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to stop tunnel");
    } finally {
      setSubmitting(false);
    }
  };

  const columns: DataTableColumn<LocalTunnel>[] = [
    {
      accessorKey: "public_url",
      header: "Public URL",
      cell: ({ row }) => (
        <div className="flex items-center gap-2">
          <span className="font-mono text-xs font-medium text-foreground">
            {row.original.public_url}
          </span>
          <CopyButton value={row.original.public_url} label="Copy URL" />
        </div>
      ),
    },
    {
      accessorKey: "local_target",
      header: "Local Target",
      cell: ({ row }) => (
        <span className="font-mono text-xs text-muted-foreground">
          {row.original.local_target}
        </span>
      ),
    },
    {
      accessorKey: "protocol",
      header: "Protocol",
      cell: ({ row }) => (
        <Badge variant="secondary" className="font-mono uppercase">
          {row.original.protocol}
        </Badge>
      ),
    },
    ...(isCloud
      ? [
          {
            accessorKey: "region",
            header: "Region",
            cell: ({ row }: { row: { original: LocalTunnel } }) => (
              <span className="font-mono text-xs text-muted-foreground">
                {row.original.region ?? "auto"}
              </span>
            ),
          } satisfies DataTableColumn<LocalTunnel>,
        ]
      : []),
    {
      accessorKey: "status",
      header: "Status",
      cell: ({ row }) => (
        <StatusBadge
          status={row.original.status === "active" ? "active" : "inactive"}
          label={row.original.status}
          pulse={row.original.status === "active"}
        />
      ),
    },
    {
      id: "actions",
      header: "",
      cell: ({ row }) => (
        <div className="flex justify-end">
          <Button
            variant="ghost"
            size="sm"
            onClick={() => setStopping(row.original)}
          >
            <StopCircleIcon size={16} />
            Stop
          </Button>
        </div>
      ),
    },
  ];

  return (
    <div className="space-y-6">
      <PageHeader
        eyebrow={`${snapshot.profile.name} · ${isCloud ? "Telpora Cloud" : "Self-Hosted Server"}`}
        title="Local Tunnels"
        description="Expose localhost services securely over WSS + Yamux using your active profile."
        actions={
          <Button onClick={() => setCreateOpen(true)}>
            <PlusIcon size={16} />
            New Tunnel
          </Button>
        }
      />

      <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
        <StatCard
          label="Active Tunnels"
          value={tunnels.length}
          icon={<PlugsConnectedIcon size={18} weight="duotone" />}
        />
        <StatCard
          label="Edition"
          value={isCloud ? "Cloud" : "Server"}
          hint={snapshot.whoami.plan}
          icon={<GlobeHemisphereWestIcon size={18} weight="duotone" />}
        />
        <StatCard
          label="Server Endpoint"
          value={snapshot.profile.server_url.replace(/^https?:\/\//, "")}
          hint={snapshot.whoami.token_prefix}
        />
      </div>

      <DataTable
        data={tunnels}
        columns={columns}
        searchable
        searchPlaceholder="Filter tunnels by URL or port…"
        emptyState={
          <EmptyState
            icon={<PlugsConnectedIcon size={22} weight="duotone" />}
            title="No active tunnels"
            description="Start an HTTP or TCP tunnel to expose a local port through your active Telpora profile."
            action={
              <Button onClick={() => setCreateOpen(true)}>
                <PlusIcon size={16} />
                Open Tunnel
              </Button>
            }
          />
        }
      />

      <Modal
        open={createOpen}
        onOpenChange={setCreateOpen}
        title="Open Local Tunnel"
        description={`Traffic will forward to 127.0.0.1 via the "${snapshot.profile.name}" profile.`}
      >
        <Form onSubmit={() => void handleStart()} errors={errors} processing={submitting}>
          <SelectInput
            name="protocol"
            label="Protocol"
            value={protocol}
            onChange={setProtocol}
            options={PROTOCOL_OPTIONS}
          />
          <PortInput
            name="local_port"
            label="Local Port (127.0.0.1)"
            value={localPort}
            onChange={setLocalPort}
            placeholder="3000"
            required
          />
          {protocol === "http" ? (
            <TextInput
              name="subdomain"
              label="Subdomain"
              optional
              placeholder="Leave blank for ephemeral subdomain"
              value={subdomain}
              onChange={setSubdomain}
            />
          ) : null}
          {isCloud ? (
            <SelectInput
              name="region"
              label="Edge Region"
              value={region}
              onChange={setRegion}
              options={REGION_OPTIONS}
              hint="Auto selects the lowest-RTT healthy region dynamically."
            />
          ) : null}
          <div className="flex justify-end gap-2 pt-2">
            <Button
              type="button"
              variant="outline"
              onClick={() => setCreateOpen(false)}
            >
              Cancel
            </Button>
            <SubmitButton>Start Tunnel</SubmitButton>
          </div>
        </Form>
      </Modal>

      <ConfirmDialog
        open={Boolean(stopping)}
        onOpenChange={(open) => {
          if (!open) setStopping(null);
        }}
        title="Stop tunnel?"
        description={
          stopping
            ? `Public traffic to ${stopping.public_url} will immediately return 404.`
            : undefined
        }
        confirmLabel="Stop Tunnel"
        loading={submitting}
        onConfirm={handleStop}
      />
    </div>
  );
}
