import * as React from "react";
import type { TcpPort } from "@telpora/shared";
import { NetworkIcon, PlusIcon, TrashIcon } from "@phosphor-icons/react";
import {
  Badge,
  Button,
  ConfirmDialog,
  CopyButton,
  DataTable,
  type DataTableColumn,
  EmptyState,
  Form,
  Modal,
  PageHeader,
  PortInput,
  SubmitButton,
  toast,
} from "@telpora/ui";
import { api, formatTimestamp, PanelApiError } from "../api";

export interface TcpPageProps {
  baseDomain: string;
}

export function TcpPage({ baseDomain }: TcpPageProps) {
  const [ports, setPorts] = React.useState<TcpPort[]>([]);
  const [loading, setLoading] = React.useState(true);
  const [createOpen, setCreateOpen] = React.useState(false);
  const [port, setPort] = React.useState<number | "">(5432);
  const [submitting, setSubmitting] = React.useState(false);
  const [deleteTarget, setDeleteTarget] = React.useState<TcpPort | null>(null);
  const [deleting, setDeleting] = React.useState(false);

  const load = React.useCallback(async () => {
    setLoading(true);
    try {
      setPorts(await api.listTcpPorts());
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to load TCP ports.");
    } finally {
      setLoading(false);
    }
  }, []);

  React.useEffect(() => {
    void load();
  }, [load]);

  const handleCreate = async () => {
    if (port === "" || port < 1 || port > 65535) return;
    setSubmitting(true);
    try {
      await api.createTcpPort({ port });
      toast.success(`TCP port ${port} reserved.`);
      setCreateOpen(false);
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to reserve TCP port.");
    } finally {
      setSubmitting(false);
    }
  };

  const handleDelete = async () => {
    if (!deleteTarget) return;
    setDeleting(true);
    try {
      await api.deleteTcpPort(deleteTarget.id);
      toast.success(`TCP port ${deleteTarget.port} deleted.`);
      setDeleteTarget(null);
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to delete TCP port.");
    } finally {
      setDeleting(false);
    }
  };

  const columns: DataTableColumn<TcpPort, unknown>[] = [
    {
      accessorKey: "port",
      header: "Public Endpoint",
      cell: ({ row }) => {
        const endpoint = `${baseDomain}:${row.original.port}`;
        return (
          <div className="flex items-center gap-1.5 font-mono text-xs">
            <span className="font-medium">{endpoint}</span>
            <CopyButton value={endpoint} />
          </div>
        );
      },
    },
    {
      id: "policy",
      header: "IP Allowlist",
      enableSorting: false,
      cell: ({ row }) => {
        const cidrs = row.original.policy?.ip_allow ?? [];
        return cidrs.length > 0 ? (
          <Badge variant="secondary">{cidrs.length} CIDRs</Badge>
        ) : (
          <span className="text-xs text-muted-foreground">Open</span>
        );
      },
    },
    {
      accessorKey: "created_at",
      header: "Reserved",
      cell: ({ row }) => (
        <span className="text-xs text-muted-foreground">
          {formatTimestamp(row.original.created_at)}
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
            size="icon-sm"
            aria-label={`Delete port ${row.original.port}`}
            onClick={() => setDeleteTarget(row.original)}
          >
            <TrashIcon size={15} />
          </Button>
        </div>
      ),
    },
  ];

  return (
    <div className="space-y-6">
      <PageHeader
        title="TCP Ports"
        description="Static raw TCP forwarding ports for databases, SSH, Redis, and custom protocols."
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <PlusIcon size={15} />
            Reserve Port
          </Button>
        }
      />

      <DataTable
        data={ports}
        columns={columns}
        loading={loading}
        getRowId={(r) => r.id}
        emptyState={
          <EmptyState
            icon={<NetworkIcon size={22} weight="duotone" />}
            title="No static TCP ports"
            description="Reserve a static port (SMTP ports 25/465/587 are blocked) for `telpora tcp`."
            action={
              <Button size="sm" onClick={() => setCreateOpen(true)}>
                <PlusIcon size={15} />
                Reserve Port
              </Button>
            }
          />
        }
      />

      <Modal
        open={createOpen}
        onOpenChange={setCreateOpen}
        title="Reserve TCP Port"
        description="Choose a public TCP port between 1024 and 65535."
      >
        <Form onSubmit={handleCreate} processing={submitting}>
          <PortInput
            name="port"
            label="TCP port"
            min={1024}
            max={65535}
            hint="Outbound SMTP ports (25, 465, 587) are permanently blocked."
            value={port}
            onChange={setPort}
            required
          />
          <div className="flex justify-end gap-2">
            <Button
              type="button"
              variant="outline"
              onClick={() => setCreateOpen(false)}
            >
              Cancel
            </Button>
            <SubmitButton loadingLabel="Reserving...">Reserve Port</SubmitButton>
          </div>
        </Form>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
        title="Release TCP port?"
        description={
          deleteTarget
            ? `Port ${deleteTarget.port} will no longer be reserved for TCP tunnels.`
            : undefined
        }
        confirmLabel="Release"
        loading={deleting}
        onConfirm={handleDelete}
      />
    </div>
  );
}
