import * as React from "react";
import type { CustomDomain } from "@telpora/shared";
import {
  CheckCircleIcon,
  GlobeIcon,
  PlusIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import {
  Button,
  ConfirmDialog,
  CopyButton,
  DiagnosablePill,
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

export interface DomainsPageProps {
  baseDomain: string;
}

export function DomainsPage({ baseDomain }: DomainsPageProps) {
  const [domains, setDomains] = React.useState<CustomDomain[]>([]);
  const [loading, setLoading] = React.useState(true);
  const [search, setSearch] = React.useState("");
  const [expandedIds, setExpandedIds] = React.useState<Record<string, boolean>>({});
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

  const verifiedCount = domains.filter((d) => Boolean(d.verified_at)).length;
  const pendingCount = domains.length - verifiedCount;
  const filtered = domains.filter((d) =>
    search.trim() ? d.host.toLowerCase().includes(search.toLowerCase()) : true,
  );

  const toggleExpand = (id: string) =>
    setExpandedIds((prev) => ({ ...prev, [id]: !prev[id] }));

  return (
    <div className="space-y-6">
      <PageHeader
        title="Custom Domains"
        description="Connect your own domains with automatic HTTPS."
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <PlusIcon size={15} />
            Add Domain
          </Button>
        }
      />

      <SplitLayout
        asideWidth="md"
        aside={
          <>
            <OverviewCard
              icon={<GlobeIcon weight="duotone" />}
              title="Domain Status"
            >
              <MetricRow
                icon={<CheckCircleIcon />}
                iconTone="success"
                label="Verified"
                value={verifiedCount}
              />
              <MetricRow
                icon={<GlobeIcon />}
                iconTone={pendingCount > 0 ? "warning" : "neutral"}
                label="Pending DNS"
                value={pendingCount}
              />
              <MetricRow label="CNAME Target" value={baseDomain} mono />
            </OverviewCard>

            <SectionCard
              title="DNS Instructions"
              description="Create a CNAME record pointing your custom hostname to your server base domain, then click Verify."
            >
              <div className="flex items-center justify-between gap-2 rounded-xl bg-card-nested px-3 py-2.5 font-mono text-xs">
                <span className="truncate text-text-heading">{baseDomain}</span>
                <CopyButton value={baseDomain} />
              </div>
            </SectionCard>
          </>
        }
      >
        {domains.length > 0 ? (
          <SearchInput
            value={search}
            onChange={setSearch}
            placeholder="Filter custom domains…"
            wrapperClassName="w-full sm:w-72"
          />
        ) : null}

        <SectionCard flush>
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
                    title="No matching domains"
                    description="Try clearing your search filter."
                    action={
                      <Button size="sm" variant="outline" onClick={() => setSearch("")}>
                        Clear filter
                      </Button>
                    }
                  />
                ) : (
                  <EmptyState
                    illustrationName="domains"
                    title="No custom domains"
                    description={
                      <>
                        Attach a custom domain like{" "}
                        <code className="font-mono text-text-heading">app.example.com</code> to
                        route HTTPS traffic through this server.
                      </>
                    }
                    action={
                      <Button size="sm" onClick={() => setCreateOpen(true)}>
                        <PlusIcon size={15} />
                        Add Domain
                      </Button>
                    }
                  />
                )
              }
            >
              {filtered.map((domain) => {
                const verified = Boolean(domain.verified_at);
                const expanded = !verified || Boolean(expandedIds[domain.id]);

                return (
                  <ResourceRow
                    key={domain.id}
                    leading={<GlobeIcon />}
                    title={<span className="font-mono text-[13.5px]">{domain.host}</span>}
                    subtitle={`Added ${formatTimestamp(domain.created_at)}`}
                    status={
                      <DiagnosablePill
                        status={verified ? "active" : "pending"}
                        label={verified ? "Verified" : "Pending DNS"}
                        diagnostic={verified ? undefined : true}
                        expanded={expanded}
                        onToggle={verified ? undefined : () => toggleExpand(domain.id)}
                      />
                    }
                    actions={
                      <div className="flex items-center gap-1">
                        {!verified ? (
                          <Button
                            variant="outline"
                            size="sm"
                            disabled={verifyingId === domain.id}
                            onClick={() => void handleVerify(domain)}
                          >
                            <CheckCircleIcon size={14} />
                            {verifyingId === domain.id ? "Checking…" : "Verify"}
                          </Button>
                        ) : (
                          <CopyButton value={`https://${domain.host}`} />
                        )}
                        <Button
                          variant="ghost"
                          size="icon-sm"
                          aria-label={`Delete ${domain.host}`}
                          onClick={() => setDeleteTarget(domain)}
                        >
                          <TrashIcon size={15} />
                        </Button>
                      </div>
                    }
                    expandedContent={
                      !verified && expanded ? (
                        <div className="space-y-2">
                          <p className="text-xs text-text-secondary">
                            Add this CNAME record at your DNS provider, then click Verify to allow automatic TLS issuance:
                          </p>
                          <div className="grid items-center gap-2 rounded-xl bg-card-nested px-3 py-2 text-xs sm:grid-cols-[64px_1fr_auto]">
                            <span className="font-mono font-semibold text-text-muted">CNAME</span>
                            <div className="flex flex-wrap items-center gap-1.5 font-mono text-text-heading">
                              <span>{domain.host}</span>
                              <span className="text-text-muted">→</span>
                              <span>{baseDomain}</span>
                            </div>
                            <CopyButton value={baseDomain} />
                          </div>
                        </div>
                      ) : undefined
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
          <div className="flex justify-end gap-2 pt-2">
            <Button
              type="button"
              variant="outline"
              onClick={() => setCreateOpen(false)}
            >
              Cancel
            </Button>
            <SubmitButton loadingLabel="Adding…">Add Domain</SubmitButton>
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
