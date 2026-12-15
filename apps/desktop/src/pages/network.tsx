import { useCallback, useEffect, useState } from "react";
import {
  ArrowClockwiseIcon,
  ArrowCounterClockwiseIcon,
  GlobeHemisphereWestIcon,
  GlobeIcon,
  PlugsConnectedIcon,
  PlusIcon,
  TrashIcon,
  TrayIcon,
} from "@phosphor-icons/react";
import type { Edition, RegionInfo } from "@telpora/shared";
import {
  Badge,
  Button,
  CodeInput,
  ConfirmDialog,
  CopyButton,
  Disclosure,
  EmptyState,
  FeatureIllustration,
  KeyValueList,
  MethodBadge,
  MetricRow,
  Modal,
  OverviewCard,
  PageHeader,
  PortInput,
  ResourceList,
  ResourceListSkeleton,
  ResourceRow,
  SectionCard,
  Sheet,
  SplitLayout,
  StatusBadge,
  StatusDot,
  TextInput,
  toast,
} from "@telpora/ui";
import { tryPrettyJson } from "../lib/format";
import { ipc } from "../lib/ipc";

export type NetworkSection = "domains" | "ports" | "regions" | "webhooks";

export interface NetworkPageProps {
  section: NetworkSection;
  edition: Edition;
  activeProfileName?: string | null;
}

interface DomainItem {
  id: string;
  host?: string;
  name?: string;
  fqdn?: string;
  status?: string;
  cname_target?: string | null;
  verification_target?: string | null;
  tls_status?: string | null;
}

interface TcpPortItem {
  id: string;
  port: number;
  region?: string | null;
}

interface InboxItem {
  id: string;
  method?: string;
  path?: string;
  host?: string;
  status?: string;
  headers?: Record<string, string> | Array<[string, string]>;
  body?: string | null;
  payload?: string | null;
  created_at?: string;
}

function extractArray<T>(raw: unknown, key: string): T[] {
  if (Array.isArray(raw)) return raw as T[];
  if (raw && typeof raw === "object" && key in raw) {
    const nested = (raw as Record<string, unknown>)[key];
    if (Array.isArray(nested)) return nested as T[];
  }
  if (raw && typeof raw === "object" && "data" in raw) {
    const nested = (raw as Record<string, unknown>).data;
    if (Array.isArray(nested)) return nested as T[];
  }
  return [];
}

function domainStatusTone(status?: string) {
  const s = (status ?? "").toLowerCase();
  if (s === "verified" || s === "active") return "active" as const;
  if (s === "failed" || s === "error") return "error" as const;
  return "pending" as const;
}

export function NetworkPage({ section, edition, activeProfileName }: NetworkPageProps) {
  const isCloud = edition === "cloud";
  const tab: NetworkSection =
    !isCloud && (section === "regions" || section === "webhooks") ? "domains" : section;
  const [loading, setLoading] = useState(true);

  const [subdomains, setSubdomains] = useState<DomainItem[]>([]);
  const [domains, setDomains] = useState<DomainItem[]>([]);
  const [ports, setPorts] = useState<TcpPortItem[]>([]);
  const [regions, setRegions] = useState<RegionInfo[]>([]);
  const [inbox, setInbox] = useState<InboxItem[]>([]);

  // Modals
  const [addSubModal, setAddSubModal] = useState(false);
  const [subName, setSubName] = useState("");
  const [addDomainModal, setAddDomainModal] = useState(false);
  const [domainHost, setDomainHost] = useState("");
  const [addPortModal, setAddPortModal] = useState(false);
  const [portInput, setPortInput] = useState<number | "">("");

  // Confirm delete
  const [deleteConfirm, setDeleteConfirm] = useState<{
    kind: "subdomain" | "domain" | "port";
    id: string;
    label: string;
  } | null>(null);

  // Webhook Inbox Drawer
  const [inspectItem, setInspectItem] = useState<InboxItem | null>(null);
  const [replayingId, setReplayingId] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      if (tab === "domains") {
        const [subs, doms] = await Promise.all([
          ipc.listSubdomains(activeProfileName).catch(() => []),
          ipc.listDomains(activeProfileName).catch(() => []),
        ]);
        setSubdomains(extractArray<DomainItem>(subs, "subdomains"));
        setDomains(extractArray<DomainItem>(doms, "domains"));
      } else if (tab === "ports") {
        const res = await ipc.listTcpPorts(activeProfileName).catch(() => []);
        setPorts(extractArray<TcpPortItem>(res, "tcp_ports"));
      } else if (tab === "regions" && isCloud) {
        const res = await ipc.listRegions(activeProfileName).catch(() => []);
        setRegions(res);
      } else if (tab === "webhooks" && isCloud) {
        const res = await ipc.listInbox(50, activeProfileName).catch(() => []);
        setInbox(extractArray<InboxItem>(res, "deliveries"));
      }
    } finally {
      setLoading(false);
    }
  }, [tab, isCloud, activeProfileName]);

  useEffect(() => {
    void load();
  }, [load]);

  const handleConfirmDelete = async () => {
    if (!deleteConfirm) return;
    const target = deleteConfirm;
    setDeleteConfirm(null);
    try {
      if (target.kind === "subdomain") {
        await ipc.deleteSubdomain(target.id, activeProfileName);
        toast.success("Subdomain released");
      } else if (target.kind === "domain") {
        await ipc.deleteDomain(target.id, activeProfileName);
        toast.success("Custom domain removed");
      } else {
        await ipc.deleteTcpPort(target.id, activeProfileName);
        toast.success("TCP port released");
      }
      void load();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  };

  const handleReplayInbox = async (item: InboxItem) => {
    setReplayingId(item.id);
    try {
      await ipc.replayInbox(item.id, activeProfileName);
      toast.success("Webhook replayed");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setReplayingId(null);
    }
  };

  const normalizedHeaders = (raw?: InboxItem["headers"]): Array<[string, string]> => {
    if (!raw) return [];
    if (Array.isArray(raw)) return raw;
    return Object.entries(raw);
  };

  const inspectRawBody = inspectItem?.body ?? inspectItem?.payload ?? "";
  const inspectPretty = tryPrettyJson(inspectRawBody);

  const headerMeta: Record<NetworkSection, { title: string; description: string }> = {
    domains: {
      title: "Domains",
      description:
        "Manage reserved subdomains and custom domains with automatic HTTPS.",
    },
    ports: {
      title: "TCP Ports",
      description:
        "Reserve stable remote TCP ports for PostgreSQL, Redis, SSH, or raw binary services.",
    },
    regions: {
      title: "Regions",
      description: "Available Telpora Cloud regions and live status.",
    },
    webhooks: {
      title: "Webhooks",
      description:
        "Webhooks saved automatically while your local tunnel is offline.",
    },
  };

  return (
    <div className="space-y-6">
      <PageHeader
        title={headerMeta[tab].title}
        description={headerMeta[tab].description}
        actions={
          <div className="flex items-center gap-2">
            {tab === "domains" ? (
              <>
                <Button size="sm" variant="outline" onClick={() => setAddSubModal(true)}>
                  <PlusIcon size={14} />
                  Subdomain
                </Button>
                <Button size="sm" onClick={() => setAddDomainModal(true)}>
                  <PlusIcon size={14} />
                  Custom Domain
                </Button>
              </>
            ) : tab === "ports" ? (
              <Button size="sm" onClick={() => setAddPortModal(true)}>
                <PlusIcon size={14} />
                Reserve Port
              </Button>
            ) : null}
            <Button
              size="icon-sm"
              variant="ghost"
              title="Refresh"
              onClick={() => void load()}
              disabled={loading}
            >
              <ArrowClockwiseIcon size={15} className={loading ? "animate-spin" : undefined} />
            </Button>
          </div>
        }
      />

      <SplitLayout
        asideWidth="sm"
        aside={
          tab === "domains" ? (
            <OverviewCard icon={<GlobeIcon weight="duotone" />} title="Domain Summary">
              <MetricRow label="Reserved Subdomains" value={subdomains.length} />
              <MetricRow label="Custom Domains" value={domains.length} />
              <MetricRow
                label="Verified Custom"
                value={domains.filter((d) => d.status === "verified" || d.status === "active").length}
              />
            </OverviewCard>
          ) : tab === "ports" ? (
            <OverviewCard icon={<PlugsConnectedIcon weight="duotone" />} title="TCP Forwarding">
              <MetricRow label="Reserved Ports" value={ports.length} />
              <p className="px-1.5 pt-2 text-xs leading-relaxed text-text-secondary">
                Reserved remote TCP ports stay stable across restarts for PostgreSQL, Redis, SSH, or
                custom binary protocols.
              </p>
            </OverviewCard>
          ) : tab === "regions" ? (
            <OverviewCard icon={<GlobeHemisphereWestIcon weight="duotone" />} title="Edge Fleet">
              <MetricRow label="Total Regions" value={regions.length} />
              <MetricRow
                label="Healthy"
                value={regions.filter((r) => r.healthy).length}
              />
            </OverviewCard>
          ) : (
            <OverviewCard icon={<TrayIcon weight="duotone" />} title="Offline Buffer">
              <MetricRow label="Buffered Deliveries" value={inbox.length} />
              <p className="px-1.5 pt-2 text-xs leading-relaxed text-text-secondary">
                Click any delivery to inspect headers and payload, or replay directly once your
                local tunnel is back online.
              </p>
            </OverviewCard>
          )
        }
      >
        {loading ? (
          <ResourceListSkeleton rows={4} />
        ) : tab === "domains" ? (
          <>
            <SectionCard
              flush
              title="Reserved Subdomains"
              description="Permanent subdomains reserved for your workspace."
              actions={
                <Button size="xs" variant="outline" onClick={() => setAddSubModal(true)}>
                  <PlusIcon size={13} />
                  Reserve
                </Button>
              }
            >
              {subdomains.length === 0 ? (
                <div className="p-6">
                  <EmptyState
                    illustration={<FeatureIllustration name="domains" size="md" />}
                    title="No reserved subdomains"
                    description="Reserve a subdomain so your public URL stays identical every time you restart a tunnel."
                    action={
                      <Button size="sm" variant="outline" onClick={() => setAddSubModal(true)}>
                        Reserve Subdomain
                      </Button>
                    }
                  />
                </div>
              ) : (
                <ResourceList contained={false}>
                  {subdomains.map((sub) => {
                    const label = sub.fqdn ?? sub.name ?? sub.host ?? sub.id;
                    return (
                      <ResourceRow
                        key={sub.id}
                        title={<span className="font-mono text-xs">{label}</span>}
                        actions={
                          <div className="flex items-center gap-1">
                            <CopyButton value={label} size="icon-xs" />
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              title="Release subdomain"
                              className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                              onClick={() =>
                                setDeleteConfirm({
                                  kind: "subdomain",
                                  id: sub.id,
                                  label,
                                })
                              }
                            >
                              <TrashIcon size={14} />
                            </Button>
                          </div>
                        }
                      />
                    );
                  })}
                </ResourceList>
              )}
            </SectionCard>

            <SectionCard
              flush
              title="Custom Domains"
              description="Bring your own hostname with automatic HTTPS."
              actions={
                <Button size="xs" variant="outline" onClick={() => setAddDomainModal(true)}>
                  <PlusIcon size={13} />
                  Add Domain
                </Button>
              }
            >
              {domains.length === 0 ? (
                <div className="px-5 py-8 text-center text-xs text-text-secondary">
                  No custom domains configured yet.
                </div>
              ) : (
                <ResourceList contained={false}>
                  {domains.map((dom) => {
                    const label = dom.host ?? dom.name ?? dom.id;
                    const verified = dom.status === "verified" || dom.status === "active";
                    const cnameTarget = dom.cname_target ?? dom.verification_target;
                    return (
                      <ResourceRow
                        key={dom.id}
                        leading={<StatusDot status={domainStatusTone(dom.status)} />}
                        title={<span className="font-mono text-xs">{label}</span>}
                        status={
                          dom.status ? (
                            <StatusBadge
                              status={domainStatusTone(dom.status)}
                              label={dom.status}
                            />
                          ) : undefined
                        }
                        actions={
                          <div className="flex items-center gap-1.5">
                            <CopyButton value={label} size="icon-xs" />
                            {!verified ? (
                              <Button
                                size="xs"
                                variant="outline"
                                onClick={async () => {
                                  try {
                                    await ipc.verifyDomain(dom.id, activeProfileName);
                                    toast.success("Verification check triggered");
                                    void load();
                                  } catch (err) {
                                    toast.error(err instanceof Error ? err.message : String(err));
                                  }
                                }}
                              >
                                Verify
                              </Button>
                            ) : null}
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              title="Remove domain"
                              className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                              onClick={() =>
                                setDeleteConfirm({
                                  kind: "domain",
                                  id: dom.id,
                                  label,
                                })
                              }
                            >
                              <TrashIcon size={14} />
                            </Button>
                          </div>
                        }
                        expandedContent={
                          !verified ? (
                            <Disclosure summary="DNS CNAME setup instructions" defaultOpen>
                              <KeyValueList
                                variant="nested"
                                items={[
                                  { label: "Record Type", value: "CNAME", mono: true },
                                  { label: "Host / Name", value: label, mono: true, copyValue: label },
                                  {
                                    label: "Target",
                                    value: cnameTarget ?? "Point CNAME to your Telpora edge host",
                                    mono: Boolean(cnameTarget),
                                    copyValue: cnameTarget ?? undefined,
                                  },
                                ]}
                              />
                            </Disclosure>
                          ) : undefined
                        }
                      />
                    );
                  })}
                </ResourceList>
              )}
            </SectionCard>
          </>
        ) : tab === "ports" ? (
          ports.length === 0 ? (
            <SectionCard>
              <EmptyState
                illustration={<FeatureIllustration name="tcp" size="lg" />}
                title="No reserved TCP ports"
                description="Reserve a stable remote TCP port for databases, SSH, or game servers."
                action={
                  <Button size="sm" onClick={() => setAddPortModal(true)}>
                    <PlusIcon size={14} />
                    Reserve Port
                  </Button>
                }
              />
            </SectionCard>
          ) : (
            <SectionCard flush title="Reserved TCP Ports">
              <ResourceList contained={false}>
                {ports.map((p) => (
                  <ResourceRow
                    key={p.id}
                    title={<span className="font-mono text-xs font-semibold">:{p.port}</span>}
                    subtitle={p.region ? `Region: ${p.region}` : "Default region"}
                    actions={
                      <div className="flex items-center gap-1">
                        <CopyButton value={String(p.port)} size="icon-xs" />
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          title="Release port"
                          className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                          onClick={() =>
                            setDeleteConfirm({
                              kind: "port",
                              id: p.id,
                              label: `:${p.port}`,
                            })
                          }
                        >
                          <TrashIcon size={14} />
                        </Button>
                      </div>
                    }
                  />
                ))}
              </ResourceList>
            </SectionCard>
          )
        ) : tab === "regions" ? (
          regions.length === 0 ? (
            <SectionCard>
              <EmptyState
                illustration={<FeatureIllustration name="fleet" size="lg" />}
                title="No edge regions available"
                description="Edge regions are discovered dynamically from Telpora Cloud."
              />
            </SectionCard>
          ) : (
            <SectionCard flush title="Discovered Edge Regions">
              <ResourceList contained={false}>
                {regions.map((reg) => (
                  <ResourceRow
                    key={reg.slug}
                    leading={<StatusDot status={reg.healthy ? "active" : "error"} />}
                    title={
                      <>
                        <span>{reg.name}</span>
                        <Badge variant="outline" className="font-mono text-[10.5px]">
                          {reg.slug}
                        </Badge>
                      </>
                    }
                    subtitle={undefined}
                    status={
                      <StatusBadge
                        status={reg.healthy ? "active" : "error"}
                        label={reg.healthy ? "Healthy" : "Degraded"}
                      />
                    }
                  />
                ))}
              </ResourceList>
            </SectionCard>
          )
        ) : inbox.length === 0 ? (
          <SectionCard>
            <EmptyState
              illustration={<FeatureIllustration name="inbox" size="lg" />}
              title="No buffered webhooks"
              description="Webhooks received while your tunnel is offline are buffered here for inspection and one-click replay."
            />
          </SectionCard>
        ) : (
          <SectionCard flush title="Buffered Webhooks">
            <ResourceList contained={false}>
              {inbox.map((item) => (
                <ResourceRow
                  key={item.id}
                  showChevron
                  onClick={() => setInspectItem(item)}
                  title={
                    <span className="flex min-w-0 items-center gap-2 font-mono text-xs">
                      <MethodBadge method={item.method ?? "POST"} />
                      <span className="truncate">
                        {item.host ?? ""}
                        {item.path ?? "/"}
                      </span>
                    </span>
                  }
                  subtitle={item.created_at ? `Received ${item.created_at}` : item.id}
                  actions={
                    <Button
                      size="xs"
                      variant="outline"
                      disabled={replayingId === item.id}
                      onClick={() => void handleReplayInbox(item)}
                    >
                      <ArrowCounterClockwiseIcon size={13} />
                      {replayingId === item.id ? "Replaying…" : "Replay"}
                    </Button>
                  }
                />
              ))}
            </ResourceList>
          </SectionCard>
        )}
      </SplitLayout>

      {/* Webhook Payload Inspector Sheet */}
      <Sheet
        open={inspectItem !== null}
        onOpenChange={(open) => {
          if (!open) setInspectItem(null);
        }}
        size="lg"
        title={
          inspectItem ? `${inspectItem.method ?? "POST"} ${inspectItem.path ?? "/"}` : "Webhook"
        }
        description={inspectItem?.host ?? inspectItem?.id}
        footer={
          inspectItem ? (
            <div className="flex w-full items-center justify-end gap-2">
              <Button variant="ghost" size="sm" onClick={() => setInspectItem(null)}>
                Close
              </Button>
              <Button
                size="sm"
                disabled={replayingId === inspectItem.id}
                onClick={() => void handleReplayInbox(inspectItem)}
              >
                <ArrowCounterClockwiseIcon size={14} />
                Replay to Tunnel
              </Button>
            </div>
          ) : null
        }
      >
        {inspectItem ? (
          <div className="space-y-4">
            <KeyValueList
              variant="nested"
              items={[
                { label: "Method", value: inspectItem.method ?? "POST", mono: true },
                {
                  label: "Endpoint",
                  value: `${inspectItem.host ?? ""}${inspectItem.path ?? "/"}`,
                  mono: true,
                  copyValue: `${inspectItem.host ?? ""}${inspectItem.path ?? "/"}`,
                },
                ...(inspectItem.created_at
                  ? [{ label: "Received", value: inspectItem.created_at, mono: true }]
                  : []),
              ]}
            />

            {normalizedHeaders(inspectItem.headers).length > 0 ? (
              <div className="space-y-1.5">
                <p className="text-[11px] font-semibold tracking-wider text-text-hint uppercase">
                  Headers
                </p>
                <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested font-mono text-xs">
                  {normalizedHeaders(inspectItem.headers).map(([k, v], idx) => (
                    <div key={`${k}-${idx}`} className="grid grid-cols-[160px_1fr] gap-2 px-3.5 py-2">
                      <span className="truncate text-text-secondary">{k}</span>
                      <span className="selectable break-all text-text-heading">{v}</span>
                    </div>
                  ))}
                </div>
              </div>
            ) : null}

            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <p className="text-[11px] font-semibold tracking-wider text-text-hint uppercase">
                  Payload
                </p>
                {inspectRawBody ? <CopyButton value={inspectPretty.formatted} size="xs" /> : null}
              </div>
              <CodeInput
                readOnly
                language={inspectPretty.isJson ? "json" : "text"}
                value={inspectPretty.formatted || "(empty body)"}
                minHeight="140px"
                maxHeight="340px"
              />
            </div>
          </div>
        ) : null}
      </Sheet>

      {/* Reserve Subdomain Modal */}
      <Modal
        open={addSubModal}
        onOpenChange={setAddSubModal}
        title="Reserve Subdomain"
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setAddSubModal(false)}>
              Cancel
            </Button>
            <Button
              size="sm"
              onClick={async () => {
                if (!subName.trim()) return;
                try {
                  await ipc.reserveSubdomain(subName.trim(), activeProfileName);
                  setSubName("");
                  setAddSubModal(false);
                  toast.success("Subdomain reserved");
                  void load();
                } catch (err) {
                  toast.error(err instanceof Error ? err.message : String(err));
                }
              }}
            >
              Reserve
            </Button>
          </div>
        }
      >
        <TextInput
          label="Subdomain"
          placeholder="my-app"
          value={subName}
          onChange={setSubName}
          autoFocus
        />
      </Modal>

      {/* Add Custom Domain Modal */}
      <Modal
        open={addDomainModal}
        onOpenChange={setAddDomainModal}
        title="Add Custom Domain"
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setAddDomainModal(false)}>
              Cancel
            </Button>
            <Button
              size="sm"
              onClick={async () => {
                if (!domainHost.trim()) return;
                try {
                  await ipc.addDomain(domainHost.trim(), activeProfileName);
                  setDomainHost("");
                  setAddDomainModal(false);
                  toast.success("Custom domain added");
                  void load();
                } catch (err) {
                  toast.error(err instanceof Error ? err.message : String(err));
                }
              }}
            >
              Add Domain
            </Button>
          </div>
        }
      >
        <TextInput
          label="Hostname"
          placeholder="hooks.company.com"
          value={domainHost}
          onChange={setDomainHost}
          autoFocus
        />
      </Modal>

      {/* Reserve TCP Port Modal */}
      <Modal
        open={addPortModal}
        onOpenChange={setAddPortModal}
        title="Reserve TCP Port"
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setAddPortModal(false)}>
              Cancel
            </Button>
            <Button
              size="sm"
              onClick={async () => {
                try {
                  await ipc.reserveTcpPort(
                    typeof portInput === "number" ? portInput : null,
                    activeProfileName,
                  );
                  setPortInput("");
                  setAddPortModal(false);
                  toast.success("TCP port reserved");
                  void load();
                } catch (err) {
                  toast.error(err instanceof Error ? err.message : String(err));
                }
              }}
            >
              Reserve
            </Button>
          </div>
        }
      >
        <PortInput
          label="Preferred Port"
          optional
          placeholder="Leave blank for auto-assigned"
          value={portInput}
          onChange={setPortInput}
          autoFocus
        />
      </Modal>

      {/* Delete Confirmation */}
      <ConfirmDialog
        open={deleteConfirm !== null}
        onOpenChange={(open) => {
          if (!open) setDeleteConfirm(null);
        }}
        variant="destructive"
        title={
          deleteConfirm?.kind === "subdomain"
            ? `Release subdomain ${deleteConfirm.label}?`
            : deleteConfirm?.kind === "domain"
              ? `Remove custom domain ${deleteConfirm.label}?`
              : `Release TCP port ${deleteConfirm?.label ?? ""}?`
        }
        description="Active tunnels currently bound to this resource will need to be restarted."
        confirmLabel="Remove"
        onConfirm={() => void handleConfirmDelete()}
      />
    </div>
  );
}
