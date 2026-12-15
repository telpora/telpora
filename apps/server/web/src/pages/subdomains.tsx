import * as React from "react";
import type { Subdomain } from "@telpora/shared";
import {
  GlobeSimpleIcon,
  PlusIcon,
  ShieldCheckIcon,
  TrashIcon,
} from "@phosphor-icons/react";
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
  ResourceList,
  ResourceListSkeleton,
  ResourceRow,
  SearchInput,
  SectionCard,
  SplitLayout,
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
  const [search, setSearch] = React.useState("");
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

  const filtered = items.filter((item) => {
    if (!search.trim()) return true;
    return item.name.toLowerCase().includes(search.toLowerCase());
  });

  const protectedCount = items.filter(
    (s) =>
      Boolean(s.policy?.basic_auth) ||
      Boolean(s.policy?.hmac) ||
      Boolean(s.policy?.ip_allow?.length),
  ).length;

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

      <SplitLayout
        asideWidth="sm"
        collapseAside={!loading && items.length === 0}
        aside={
          <OverviewCard
            icon={<GlobeSimpleIcon weight="duotone" />}
            title="Subdomain Pool"
          >
            <MetricRow
              icon={<GlobeSimpleIcon />}
              iconTone="accent"
              label="Reserved"
              value={items.length}
            />
            <MetricRow
              icon={<ShieldCheckIcon />}
              iconTone={protectedCount > 0 ? "success" : "neutral"}
              label="Policy Protected"
              value={protectedCount}
            />
            <MetricRow label="Base Domain" value={`*.${baseDomain}`} mono />
          </OverviewCard>
        }
      >
        {items.length > 0 ? (
          <SearchInput
            value={search}
            onChange={setSearch}
            placeholder="Filter reserved subdomains…"
            wrapperClassName="w-full sm:w-72"
          />
        ) : null}

        <SectionCard flush>
          {loading ? (
            <div className="p-4">
              <ResourceListSkeleton rows={4} />
            </div>
          ) : (
            <ResourceList
              contained={false}
              emptyState={
                search.trim() ? (
                  <EmptyState
                    filtered
                    title="No matching subdomains"
                    description="Try a different search term."
                    action={
                      <Button size="sm" variant="outline" onClick={() => setSearch("")}>
                        Clear filter
                      </Button>
                    }
                  />
                ) : (
                  <EmptyState
                    illustrationName="domains"
                    title="No reserved subdomains"
                    description={
                      <>
                        Reserve a stable subdomain like{" "}
                        <code className="font-mono text-text-heading">api</code> or{" "}
                        <code className="font-mono text-text-heading">webhooks</code> so your URL
                        never changes across reconnects.
                      </>
                    }
                    action={
                      <Button size="sm" onClick={() => setCreateOpen(true)}>
                        <PlusIcon size={15} />
                        Reserve Subdomain
                      </Button>
                    }
                  />
                )
              }
            >
              {filtered.map((item) => {
                const fqdn = `${item.name}.${baseDomain}`;
                const p = item.policy;
                const guards: string[] = [];
                if (p?.basic_auth) guards.push("Basic Auth");
                if (p?.ip_allow?.length) guards.push(`${p.ip_allow.length} CIDRs`);
                if (p?.hmac) guards.push("HMAC");

                return (
                  <ResourceRow
                    key={item.id}
                    leading={<GlobeSimpleIcon />}
                    title={
                      <>
                        <span className="font-mono text-[13.5px]">{fqdn}</span>
                        {guards.map((g) => (
                          <Badge key={g} variant="secondary" className="text-[11px]">
                            {g}
                          </Badge>
                        ))}
                      </>
                    }
                    subtitle={`Reserved ${formatTimestamp(item.created_at)}`}
                    actions={
                      <div className="flex items-center gap-1">
                        <CopyButton value={`https://${fqdn}`} />
                        <Button
                          variant="ghost"
                          size="icon-sm"
                          aria-label={`Delete ${item.name}`}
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
          <div className="flex justify-end gap-2 pt-2">
            <Button
              type="button"
              variant="outline"
              onClick={() => setCreateOpen(false)}
            >
              Cancel
            </Button>
            <SubmitButton loadingLabel="Reserving…">Reserve</SubmitButton>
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
