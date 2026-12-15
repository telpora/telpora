import * as React from "react";
import type { TcpPort } from "@telpora/shared";
import { NetworkIcon, PlusIcon, ShieldCheckIcon, TrashIcon } from "@phosphor-icons/react";
import {
  Badge,
  Button,
  ConfirmDialog,
  CopyButton,
  EmptyState,
  Form,
  MetricRow,
  Modal,
  OverviewCard,
  PageHeader,
  PortInput,
  ProtocolBadge,
  ResourceList,
  ResourceListSkeleton,
  ResourceRow,
  SectionCard,
  SplitLayout,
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

  const restrictedCount = ports.filter((p) => (p.policy?.ip_allow?.length ?? 0) > 0).length;

  return (
    <div className="space-y-6">
      <PageHeader
        title="TCP Ports"
        description="Static raw TCP forwarding ports for databases, SSH, Redis, and custom binary protocols."
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <PlusIcon size={15} />
            Reserve Port
          </Button>
        }
      />

      <SplitLayout
        asideWidth="sm"
        collapseAside={!loading && ports.length === 0}
        aside={
          <OverviewCard icon={<NetworkIcon weight="duotone" />} title="TCP Forwarding">
            <MetricRow
              icon={<NetworkIcon />}
              iconTone="accent"
              label="Reserved Ports"
              value={ports.length}
            />
            <MetricRow
              icon={<ShieldCheckIcon />}
              iconTone={restrictedCount > 0 ? "success" : "neutral"}
              label="IP Allowlisted"
              value={restrictedCount}
            />
            <MetricRow label="Server Host" value={baseDomain} mono />
          </OverviewCard>
        }
      >
        <SectionCard flush>
          {loading ? (
            <div className="p-4">
              <ResourceListSkeleton rows={3} />
            </div>
          ) : (
            <ResourceList
              contained={false}
              emptyState={
                <EmptyState
                  illustrationName="tcp"
                  title="No static TCP ports"
                  description={
                    <>
                      Reserve a static port (SMTP ports 25, 465, and 587 are blocked) for{" "}
                      <code className="font-mono text-text-heading">telpora tcp</code>.
                    </>
                  }
                  action={
                    <Button size="sm" onClick={() => setCreateOpen(true)}>
                      <PlusIcon size={15} />
                      Reserve Port
                    </Button>
                  }
                />
              }
            >
              {ports.map((item) => {
                const endpoint = `${baseDomain}:${item.port}`;
                const cidrs = item.policy?.ip_allow ?? [];
                return (
                  <ResourceRow
                    key={item.id}
                    leading={<NetworkIcon />}
                    title={
                      <>
                        <span className="font-mono text-[13.5px]">{endpoint}</span>
                        <ProtocolBadge protocol="TCP" />
                        {cidrs.length > 0 ? (
                          <Badge variant="secondary" className="text-[11px]">
                            {cidrs.length} CIDRs
                          </Badge>
                        ) : null}
                      </>
                    }
                    subtitle={`Reserved ${formatTimestamp(item.created_at)}`}
                    actions={
                      <div className="flex items-center gap-1">
                        <CopyButton value={endpoint} />
                        <Button
                          variant="ghost"
                          size="icon-sm"
                          aria-label={`Delete port ${item.port}`}
                          onClick={() => setDeleteTarget(item)}
                        >
                          <TrashIcon size={15} />
                        </Button>
                      </div>
                    }
                  />
                );
              })}
            </ResourceList>
          )}
        </SectionCard>
      </SplitLayout>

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
          <div className="flex justify-end gap-2 pt-2">
            <Button
              type="button"
              variant="outline"
              onClick={() => setCreateOpen(false)}
            >
              Cancel
            </Button>
            <SubmitButton loadingLabel="Reserving…">Reserve Port</SubmitButton>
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
