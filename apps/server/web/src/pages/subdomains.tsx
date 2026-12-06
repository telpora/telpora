import * as React from "react";
import type { Subdomain } from "@telpora/shared";
import { GlobeSimpleIcon, PlusIcon, TrashIcon } from "@phosphor-icons/react";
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
  SubmitButton,
  TextInput,
  toast,
} from "@telpora/ui";
import { api, formatTimestamp, PanelApiError } from "../api";

export interface SubdomainsPageProps {
  baseDomain: string;
}

export function SubdomainsPage({ baseDomain }: SubdomainsPageProps) {
  const [items, setItems] = React.useState<Subdomain[]>([]);
  const [loading, setLoading] = React.useState(true);
  const [createOpen, setCreateOpen] = React.useState(false);
  const [name, setName] = React.useState("");
  const [submitting, setSubmitting] = React.useState(false);
  const [deleteTarget, setDeleteTarget] = React.useState<Subdomain | null>(null);
  const [deleting, setDeleting] = React.useState(false);

  const load = React.useCallback(async () => {
    setLoading(true);
    try {
      setItems(await api.listSubdomains());
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to load subdomains.");
    } finally {
      setLoading(false);
    }
  }, []);

  React.useEffect(() => {
    void load();
  }, [load]);

  const handleCreate = async () => {
    if (!name.trim()) return;
    setSubmitting(true);
    try {
      await api.createSubdomain({ name: name.trim().toLowerCase() });
      toast.success("Subdomain reserved.");
      setName("");
      setCreateOpen(false);
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to reserve subdomain.");
    } finally {
      setSubmitting(false);
    }
  };

  const handleDelete = async () => {
    if (!deleteTarget) return;
    setDeleting(true);
    try {
      await api.deleteSubdomain(deleteTarget.id);
      toast.success("Subdomain deleted.");
      setDeleteTarget(null);
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to delete subdomain.");
    } finally {
      setDeleting(false);
    }
  };

  const columns: DataTableColumn<Subdomain, unknown>[] = [
    {
      accessorKey: "name",
      header: "Subdomain",
      cell: ({ row }) => {
        const fqdn = `${row.original.name}.${baseDomain}`;
        return (
          <div className="flex items-center gap-1.5 font-mono text-xs">
            <span className="font-medium text-foreground">{fqdn}</span>
            <CopyButton value={`https://${fqdn}`} />
          </div>
        );
      },
    },
    {
      id: "policy",
      header: "Edge Policy",
      enableSorting: false,
      cell: ({ row }) => {
        const p = row.original.policy;
        const badges: string[] = [];
        if (p?.basic_auth) badges.push("Basic Auth");
        if (p?.ip_allow?.length) badges.push(`${p.ip_allow.length} CIDRs`);
        if (p?.hmac) badges.push("HMAC");
        return badges.length > 0 ? (
          <div className="flex flex-wrap gap-1">
            {badges.map((b) => (
              <Badge key={b} variant="secondary">
                {b}
              </Badge>
            ))}
          </div>
        ) : (
          <span className="text-xs text-muted-foreground">None</span>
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
            aria-label={`Delete ${row.original.name}`}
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
        title="Reserved Subdomains"
        description={`Static hostnames under *.${baseDomain} that stay pinned across reconnects.`}
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <PlusIcon size={15} />
            Reserve Subdomain
          </Button>
        }
      />

      <DataTable
        data={items}
        columns={columns}
        loading={loading}
        searchable
        searchPlaceholder="Filter subdomains..."
        getRowId={(r) => r.id}
        emptyState={
          <EmptyState
            icon={<GlobeSimpleIcon size={22} weight="duotone" />}
            title="No reserved subdomains"
            description="Reserve a stable subdomain like `api` or `webhooks` so your URL never changes."
            action={
              <Button size="sm" onClick={() => setCreateOpen(true)}>
                <PlusIcon size={15} />
                Reserve Subdomain
              </Button>
            }
          />
        }
      />

      <Modal
        open={createOpen}
        onOpenChange={setCreateOpen}
        title="Reserve Subdomain"
        description={`Attach a static hostname under .${baseDomain}.`}
      >
        <Form onSubmit={handleCreate} processing={submitting}>
          <TextInput
            name="name"
            label="Subdomain label"
            placeholder="api"
            hint={`Resolves to ${name.trim() || "api"}.${baseDomain}`}
            value={name}
            onChange={setName}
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
            <SubmitButton loadingLabel="Reserving...">Reserve</SubmitButton>
          </div>
        </Form>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
        title="Delete reserved subdomain?"
        description={
          deleteTarget
            ? `Release ${deleteTarget.name}.${baseDomain} and any edge policy attached to it.`
            : undefined
        }
        confirmLabel="Delete"
        loading={deleting}
        onConfirm={handleDelete}
      />
    </div>
  );
}
