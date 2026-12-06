import * as React from "react";
import type { CustomDomain } from "@telpora/shared";
import { CheckCircleIcon, GlobeIcon, PlusIcon, TrashIcon } from "@phosphor-icons/react";
import {
  AlertBanner,
  Button,
  ConfirmDialog,
  CopyButton,
  DataTable,
  type DataTableColumn,
  EmptyState,
  Form,
  Modal,
  PageHeader,
  StatusBadge,
  SubmitButton,
  TextInput,
  toast,
} from "@telpora/ui";
import { api, formatTimestamp, PanelApiError } from "../api";

export interface DomainsPageProps {
  baseDomain: string;
}

export function DomainsPage({ baseDomain }: DomainsPageProps) {
  const [domains, setDomains] = React.useState<CustomDomain[]>([]);
  const [loading, setLoading] = React.useState(true);
  const [createOpen, setCreateOpen] = React.useState(false);
  const [host, setHost] = React.useState("");
  const [submitting, setSubmitting] = React.useState(false);
  const [verifyingId, setVerifyingId] = React.useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = React.useState<CustomDomain | null>(null);
  const [deleting, setDeleting] = React.useState(false);

  const load = React.useCallback(async () => {
    setLoading(true);
    try {
      setDomains(await api.listDomains());
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to load domains.");
    } finally {
      setLoading(false);
    }
  }, []);

  React.useEffect(() => {
    void load();
  }, [load]);

  const handleCreate = async () => {
    if (!host.trim()) return;
    setSubmitting(true);
    try {
      await api.createDomain({ host: host.trim().toLowerCase() });
      toast.success("Custom domain added.");
      setHost("");
      setCreateOpen(false);
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to add domain.");
    } finally {
      setSubmitting(false);
    }
  };

  const handleVerify = async (domain: CustomDomain) => {
    setVerifyingId(domain.id);
    try {
      await api.verifyDomain(domain.id);
      toast.success(`${domain.host} verified.`);
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Verification failed.");
    } finally {
      setVerifyingId(null);
    }
  };

  const handleDelete = async () => {
    if (!deleteTarget) return;
    setDeleting(true);
    try {
      await api.deleteDomain(deleteTarget.id);
      toast.success("Custom domain removed.");
      setDeleteTarget(null);
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to remove domain.");
    } finally {
      setDeleting(false);
    }
  };

  const columns: DataTableColumn<CustomDomain, unknown>[] = [
    {
      accessorKey: "host",
      header: "Domain",
      cell: ({ row }) => (
        <div className="flex items-center gap-1.5 font-mono text-xs">
          <span className="font-medium">{row.original.host}</span>
          <CopyButton value={`https://${row.original.host}`} />
        </div>
      ),
    },
    {
      id: "status",
      header: "TLS Status",
      cell: ({ row }) =>
        row.original.verified_at ? (
          <StatusBadge status="active" label="Verified" />
        ) : (
          <StatusBadge status="pending" label="Pending DNS" />
        ),
    },
    {
      accessorKey: "created_at",
      header: "Added",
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
        <div className="flex items-center justify-end gap-1">
          {!row.original.verified_at ? (
            <Button
              variant="outline"
              size="sm"
              disabled={verifyingId === row.original.id}
              onClick={() => void handleVerify(row.original)}
            >
              <CheckCircleIcon size={15} />
              Verify
            </Button>
          ) : null}
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={`Delete ${row.original.host}`}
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
        title="Custom Domains"
        description="Bring your own hostname with automatic ACME or Caddy On-Demand TLS."
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <PlusIcon size={15} />
            Add Domain
          </Button>
        }
      />

      <AlertBanner
        variant="info"
        title="DNS setup"
        description={`Point a CNAME record for your custom domain to ${baseDomain}, then click Verify to allow TLS issuance.`}
      />

      <DataTable
        data={domains}
        columns={columns}
        loading={loading}
        searchable
        searchPlaceholder="Filter domains..."
        getRowId={(r) => r.id}
        emptyState={
          <EmptyState
            icon={<GlobeIcon size={22} weight="duotone" />}
            title="No custom domains"
            description="Attach a custom domain like `app.example.com` to route traffic through this server."
            action={
              <Button size="sm" onClick={() => setCreateOpen(true)}>
                <PlusIcon size={15} />
                Add Domain
              </Button>
            }
          />
        }
      />

      <Modal
        open={createOpen}
        onOpenChange={setCreateOpen}
        title="Add Custom Domain"
        description={`Create a CNAME pointing to ${baseDomain} before verifying.`}
      >
        <Form onSubmit={handleCreate} processing={submitting}>
          <TextInput
            name="host"
            label="Hostname"
            placeholder="hooks.example.com"
            value={host}
            onChange={setHost}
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
            <SubmitButton loadingLabel="Adding...">Add Domain</SubmitButton>
          </div>
        </Form>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
        title="Remove custom domain?"
        description={
          deleteTarget
            ? `${deleteTarget.host} will stop routing traffic and TLS issuance will be denied.`
            : undefined
        }
        confirmLabel="Remove"
        loading={deleting}
        onConfirm={handleDelete}
      />
    </div>
  );
}
