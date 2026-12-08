import { useCallback, useEffect, useState } from "react";
import {
  ArrowClockwiseIcon,
  GlobeHemisphereWestIcon,
  GlobeIcon,
  PlugsConnectedIcon,
  PlusIcon,
  TrashIcon,
  TrayIcon,
} from "@phosphor-icons/react";
import type { Edition, RegionInfo } from "@telpora/shared";
import { Button, CopyButton, EmptyState, Modal, TextInput, cn, toast } from "@telpora/ui";
import { ipc } from "../lib/ipc";

export interface NetworkPageProps {
  edition: Edition;
  activeProfileName?: string | null;
}

type NetworkTab = "domains" | "ports" | "regions" | "inbox";

interface DomainItem {
  id: string;
  host?: string;
  name?: string;
  fqdn?: string;
  status?: string;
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

export function NetworkPage({ edition, activeProfileName }: NetworkPageProps) {
  const isCloud = edition === "cloud";
  const [tab, setTab] = useState<NetworkTab>("domains");
  const [loading, setLoading] = useState(false);

  const [subdomains, setSubdomains] = useState<DomainItem[]>([]);
  const [domains, setDomains] = useState<DomainItem[]>([]);
  const [ports, setPorts] = useState<TcpPortItem[]>([]);
  const [regions, setRegions] = useState<RegionInfo[]>([]);
  const [inbox, setInbox] = useState<InboxItem[]>([]);

  const [addSubModal, setAddSubModal] = useState(false);
  const [subName, setSubName] = useState("");
  const [addDomainModal, setAddDomainModal] = useState(false);
  const [domainHost, setDomainHost] = useState("");
  const [addPortModal, setAddPortModal] = useState(false);
  const [portInput, setPortInput] = useState("");

  useEffect(() => {
    if (!isCloud && (tab === "regions" || tab === "inbox")) {
      setTab("domains");
    }
  }, [isCloud, tab]);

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
      } else if (tab === "inbox" && isCloud) {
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

  const tabs: Array<{ id: NetworkTab; label: string; icon: typeof GlobeIcon }> = [
    { id: "domains", label: "Domains", icon: GlobeIcon },
    { id: "ports", label: "TCP Ports", icon: PlugsConnectedIcon },
    ...(isCloud
      ? [
          { id: "regions" as const, label: "Regions", icon: GlobeHemisphereWestIcon },
          { id: "inbox" as const, label: "Webhook Inbox", icon: TrayIcon },
        ]
      : []),
  ];

  return (
    <div className="telpora-view-enter flex min-h-0 flex-1 flex-col overflow-hidden">
      {/* Header Tab Bar */}
      <div className="flex shrink-0 items-center justify-between border-b border-border/50 px-5 py-2">
        <div className="flex items-center gap-1">
          {tabs.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              onClick={() => setTab(id)}
              className={cn(
                "inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs font-medium transition-colors",
                tab === id
                  ? "bg-foreground/[0.08] text-foreground"
                  : "text-muted-foreground hover:text-foreground",
              )}
            >
              <Icon size={13} />
              <span>{label}</span>
            </button>
          ))}
        </div>

        <div className="flex items-center gap-1.5">
          {tab === "domains" ? (
            <>
              <Button size="sm" variant="outline" onClick={() => setAddSubModal(true)}>
                <PlusIcon size={13} className="mr-1" />
                Subdomain
              </Button>
              <Button size="sm" variant="outline" onClick={() => setAddDomainModal(true)}>
                <PlusIcon size={13} className="mr-1" />
                Custom Domain
              </Button>
            </>
          ) : tab === "ports" ? (
            <Button size="sm" variant="outline" onClick={() => setAddPortModal(true)}>
              <PlusIcon size={13} className="mr-1" />
              Reserve Port
            </Button>
          ) : null}
          <Button size="sm" variant="ghost" onClick={() => void load()} disabled={loading}>
            <ArrowClockwiseIcon size={14} className={loading ? "animate-spin" : undefined} />
          </Button>
        </div>
      </div>

      {/* Body */}
      <div className="min-h-0 flex-1 overflow-y-auto p-6">
        <div className="mx-auto max-w-[860px] space-y-6">
          {tab === "domains" ? (
            <>
              <section className="space-y-2.5">
                <h2 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
                  Reserved Subdomains
                </h2>
                {subdomains.length === 0 ? (
                  <div className="rounded-xl border border-dashed border-border/60 px-4 py-6 text-center text-xs text-muted-foreground">
                    No reserved subdomains yet.
                  </div>
                ) : (
                  <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                    {subdomains.map((sub) => {
                      const label = sub.fqdn ?? sub.name ?? sub.host ?? sub.id;
                      return (
                        <div
                          key={sub.id}
                          className="flex items-center justify-between gap-3 px-4 py-2.5 text-xs"
                        >
                          <div className="flex items-center gap-2 font-mono text-foreground">
                            <span>{label}</span>
                            <CopyButton value={label} size="icon-xs" />
                          </div>
                          <button
                            type="button"
                            onClick={async () => {
                              await ipc.deleteSubdomain(sub.id, activeProfileName);
                              toast.success("Subdomain removed");
                              void load();
                            }}
                            className="text-muted-foreground hover:text-destructive"
                          >
                            <TrashIcon size={14} />
                          </button>
                        </div>
                      );
                    })}
                  </div>
                )}
              </section>

              <section className="space-y-2.5">
                <h2 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
                  Custom Domains
                </h2>
                {domains.length === 0 ? (
                  <div className="rounded-xl border border-dashed border-border/60 px-4 py-6 text-center text-xs text-muted-foreground">
                    No custom domains configured.
                  </div>
                ) : (
                  <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                    {domains.map((dom) => {
                      const label = dom.host ?? dom.name ?? dom.id;
                      return (
                        <div
                          key={dom.id}
                          className="flex items-center justify-between gap-3 px-4 py-2.5 text-xs"
                        >
                          <div className="flex items-center gap-2.5">
                            <span className="font-mono text-foreground">{label}</span>
                            {dom.status ? (
                              <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground uppercase">
                                {dom.status}
                              </span>
                            ) : null}
                          </div>
                          <div className="flex items-center gap-2">
                            {dom.status !== "verified" ? (
                              <Button
                                size="sm"
                                variant="outline"
                                onClick={async () => {
                                  await ipc.verifyDomain(dom.id, activeProfileName);
                                  toast.success("Verification check triggered");
                                  void load();
                                }}
                              >
                                Verify
                              </Button>
                            ) : null}
                            <button
                              type="button"
                              onClick={async () => {
                                await ipc.deleteDomain(dom.id, activeProfileName);
                                toast.success("Domain removed");
                                void load();
                              }}
                              className="text-muted-foreground hover:text-destructive"
                            >
                              <TrashIcon size={14} />
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </section>
            </>
          ) : tab === "ports" ? (
            ports.length === 0 ? (
              <EmptyState
                icon={<PlugsConnectedIcon size={24} weight="duotone" />}
                title="No reserved TCP ports"
                description="Reserve a stable remote TCP port for databases, SSH, or game servers."
                action={
                  <Button size="sm" onClick={() => setAddPortModal(true)}>
                    Reserve Port
                  </Button>
                }
              />
            ) : (
              <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                {ports.map((p) => (
                  <div
                    key={p.id}
                    className="flex items-center justify-between px-4 py-2.5 text-xs"
                  >
                    <div className="flex items-center gap-2.5 font-mono">
                      <span className="font-medium text-foreground">:{p.port}</span>
                      {p.region ? (
                        <span className="text-muted-foreground">{p.region}</span>
                      ) : null}
                    </div>
                    <button
                      type="button"
                      onClick={async () => {
                        await ipc.deleteTcpPort(p.id, activeProfileName);
                        toast.success("Port released");
                        void load();
                      }}
                      className="text-muted-foreground hover:text-destructive"
                    >
                      <TrashIcon size={14} />
                    </button>
                  </div>
                ))}
              </div>
            )
          ) : tab === "regions" ? (
            regions.length === 0 ? (
              <EmptyState
                icon={<GlobeHemisphereWestIcon size={24} weight="duotone" />}
                title="No edge regions available"
                description="Edge regions are discovered dynamically from Telpora Cloud."
              />
            ) : (
              <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                {regions.map((reg) => (
                  <div
                    key={reg.slug}
                    className="flex items-center justify-between px-4 py-3 text-xs"
                  >
                    <div className="flex items-center gap-2.5">
                      <span
                        className={cn(
                          "size-2 rounded-full",
                          reg.healthy ? "bg-success" : "bg-destructive",
                        )}
                      />
                      <span className="font-medium text-foreground">{reg.name}</span>
                      <span className="font-mono text-muted-foreground">{reg.slug}</span>
                    </div>
                    <span className="font-mono text-[11px] text-muted-foreground">
                      {reg.healthy ? "Healthy" : "Degraded"}
                    </span>
                  </div>
                ))}
              </div>
            )
          ) : inbox.length === 0 ? (
            <EmptyState
              icon={<TrayIcon size={24} weight="duotone" />}
              title="Webhook Inbox is empty"
              description="Webhooks received while your tunnel is offline are buffered here for one-click replay."
            />
          ) : (
            <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
              {inbox.map((item) => (
                <div
                  key={item.id}
                  className="flex items-center justify-between gap-3 px-4 py-2.5 text-xs"
                >
                  <div className="flex min-w-0 items-center gap-2.5 font-mono">
                    <span className="font-semibold text-foreground">{item.method ?? "POST"}</span>
                    <span className="truncate text-muted-foreground">
                      {item.host ?? ""}
                      {item.path ?? "/"}
                    </span>
                  </div>
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={async () => {
                      await ipc.replayInbox(item.id, activeProfileName);
                      toast.success("Webhook replayed");
                    }}
                  >
                    Replay
                  </Button>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>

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
                    portInput.trim() ? Number(portInput.trim()) : null,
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
        <TextInput
          label="Preferred Port"
          placeholder="Leave blank for auto-assigned"
          value={portInput}
          onChange={setPortInput}
          autoFocus
        />
      </Modal>
    </div>
  );
}
