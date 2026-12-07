import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ArrowsClockwiseIcon,
  CheckCircleIcon,
  CopyIcon,
  GlobeIcon,
  LinkSimpleIcon,
  MagnifyingGlassIcon,
  PlugsConnectedIcon,
  PlusIcon,
  ShieldCheckIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import {
  Badge,
  Button,
  Card,
  CardContent,
  ConfirmDialog,
  EmptyState,
  PageHeader,
  StatusBadge,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  TextInput,
  toast,
} from "@telpora/ui";
import type { ProfileSnapshot } from "@telpora/shared";
import { extractArray } from "../lib/format";
import { ipc } from "../lib/ipc";

interface DomainsPageProps {
  activeSnapshot: ProfileSnapshot | null;
  onStartTunnel?: () => void;
}

function getSubdomainLabel(s: Record<string, unknown>): string {
  return String(s.full_domain ?? s.host ?? s.name ?? s.subdomain ?? "");
}

function getSubdomainSlug(s: Record<string, unknown>): string {
  return String(s.subdomain ?? s.name ?? s.host ?? "");
}

function getDomainHost(d: Record<string, unknown>): string {
  return String(d.host ?? d.domain ?? d.hostname ?? "");
}

function getDomainStatus(d: Record<string, unknown>): "active" | "pending" | "error" {
  const raw = String(d.status ?? d.verification_status ?? "").toLowerCase();
  if (raw === "verified" || raw === "active" || raw === "ready" || d.verified === true) {
    return "active";
  }
  if (raw === "failed" || raw === "error" || raw === "revoked") {
    return "error";
  }
  return "pending";
}

export function DomainsPage({ activeSnapshot, onStartTunnel }: DomainsPageProps) {
  const activeProfileName = activeSnapshot?.profile.name ?? null;
  const [subdomains, setSubdomains] = useState<Array<Record<string, unknown>>>([]);
  const [domains, setDomains] = useState<Array<Record<string, unknown>>>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [search, setSearch] = useState("");

  const [newSub, setNewSub] = useState("");
  const [reservingSub, setReservingSub] = useState(false);

  const [newDomain, setNewDomain] = useState("");
  const [addingDomain, setAddingDomain] = useState(false);
  const [verifyingId, setVerifyingId] = useState<string | null>(null);

  const [deleteTarget, setDeleteTarget] = useState<{
    kind: "subdomain" | "domain";
    id: string;
    label: string;
  } | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const [subs, doms] = await Promise.all([
        ipc.listSubdomains(activeProfileName).catch(() => []),
        ipc.listDomains(activeProfileName).catch(() => []),
      ]);
      setSubdomains(extractArray(subs));
      setDomains(extractArray(doms));
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  }, [activeProfileName]);

  useEffect(() => {
    void load();
  }, [load]);

  const verifiedDomainsCount = useMemo(
    () => domains.filter((d) => getDomainStatus(d) === "active").length,
    [domains],
  );
  const pendingDomainsCount = domains.length - verifiedDomainsCount;

  const filteredSubdomains = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return subdomains;
    return subdomains.filter((s) =>
      `${getSubdomainLabel(s)} ${getSubdomainSlug(s)}`.toLowerCase().includes(q),
    );
  }, [subdomains, search]);

  const filteredDomains = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return domains;
    return domains.filter((d) => getDomainHost(d).toLowerCase().includes(q));
  }, [domains, search]);

  const handleReserveSubdomain = async () => {
    const slug = newSub.trim().toLowerCase();
    if (!slug) return;
    setReservingSub(true);
    try {
      await ipc.reserveSubdomain(slug, activeProfileName);
      setNewSub("");
      toast.success(`Reserved subdomain "${slug}"`);
      await load();
    } catch (err) {
      toast.error(String(err));
    } finally {
      setReservingSub(false);
    }
  };

  const handleAddDomain = async () => {
    const host = newDomain.trim().toLowerCase();
    if (!host) return;
    setAddingDomain(true);
    try {
      await ipc.addDomain(host, activeProfileName);
      setNewDomain("");
      toast.success(`Added custom domain "${host}"`);
      await load();
    } catch (err) {
      toast.error(String(err));
    } finally {
      setAddingDomain(false);
    }
  };

  const handleVerifyDomain = async (id: string, host: string) => {
    setVerifyingId(id);
    try {
      await ipc.verifyDomain(id, activeProfileName);
      toast.success(`DNS verification triggered for ${host}`);
      await load();
    } catch (err) {
      toast.error(String(err));
    } finally {
      setVerifyingId(null);
    }
  };

  const handleConfirmDelete = async () => {
    if (!deleteTarget) return;
    const { kind, id, label } = deleteTarget;
    setDeleteTarget(null);
    try {
      if (kind === "subdomain") {
        await ipc.deleteSubdomain(id, activeProfileName);
        toast.success(`Released subdomain "${label}"`);
      } else {
        await ipc.deleteDomain(id, activeProfileName);
        toast.success(`Removed custom domain "${label}"`);
      }
      await load();
    } catch (err) {
      toast.error(String(err));
    }
  };

  const copyText = (text: string, label: string) => {
    void navigator.clipboard.writeText(text);
    toast.success(`Copied ${label}`);
  };

  return (
    <div className="space-y-6">
      <PageHeader
        title="Domains"
        description="Reserve permanent subdomains for webhooks & previews, and bind custom hostnames with automatic on-demand TLS."
        actions={
          <div className="flex items-center gap-2">
            <Button
              variant="outline"
              size="sm"
              disabled={loading}
              onClick={() => void load()}
            >
              <ArrowsClockwiseIcon
                className={loading ? "size-3.5 animate-spin" : "size-3.5"}
              />
              Refresh
            </Button>
            {onStartTunnel && (
              <Button size="sm" onClick={onStartTunnel}>
                <PlugsConnectedIcon className="size-3.5" />
                New Tunnel
              </Button>
            )}
          </div>
        }
      />

      {error && (
        <div className="rounded-xl border border-destructive/30 bg-destructive/10 px-4 py-2.5 text-xs text-destructive">
          {error}
        </div>
      )}

      {/* Summary KPI Strip */}
      <div className="grid gap-3 sm:grid-cols-3">
        <Card className="border-border/60 bg-card/80 shadow-none">
          <CardContent className="flex items-center justify-between p-4">
            <div className="space-y-1">
              <p className="text-[11px] font-medium text-muted-foreground">
                Reserved Subdomains
              </p>
              <p className="font-mono text-2xl font-semibold tracking-tight tabular-nums">
                {subdomains.length}
              </p>
              <p className="text-[11px] text-muted-foreground">
                Stable URLs for webhooks &amp; demos
              </p>
            </div>
            <div className="flex size-10 items-center justify-center rounded-xl bg-brand-accent/15 text-foreground">
              <LinkSimpleIcon size={20} weight="duotone" />
            </div>
          </CardContent>
        </Card>

        <Card className="border-border/60 bg-card/80 shadow-none">
          <CardContent className="flex items-center justify-between p-4">
            <div className="space-y-1">
              <p className="text-[11px] font-medium text-muted-foreground">
                Custom TLS Domains
              </p>
              <p className="font-mono text-2xl font-semibold tracking-tight tabular-nums">
                {domains.length}
              </p>
              <p className="text-[11px] text-muted-foreground">
                {verifiedDomainsCount} verified · {pendingDomainsCount} pending DNS
              </p>
            </div>
            <div className="flex size-10 items-center justify-center rounded-xl bg-emerald-500/15 text-emerald-500">
              <ShieldCheckIcon size={20} weight="duotone" />
            </div>
          </CardContent>
        </Card>

        <Card className="border-border/60 bg-card/80 shadow-none">
          <CardContent className="flex items-center justify-between p-4">
            <div className="space-y-1">
              <p className="text-[11px] font-medium text-muted-foreground">
                Active Profile
              </p>
              <p className="truncate text-base font-semibold tracking-tight">
                {activeProfileName ?? "None"}
              </p>
              <p className="text-[11px] text-muted-foreground capitalize">
                {activeSnapshot?.profile.edition ?? "disconnected"} profile
              </p>
            </div>
            <div className="flex size-10 items-center justify-center rounded-xl bg-foreground/[0.06] text-muted-foreground">
              <GlobeIcon size={20} weight="duotone" />
            </div>
          </CardContent>
        </Card>
      </div>

      {/* Main Tabbed Workspace */}
      <Tabs defaultValue="subdomains" className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <TabsList>
            <TabsTrigger value="subdomains">
              Subdomains
              <span className="rounded-full bg-foreground/[0.08] px-1.5 py-0.5 font-mono text-[10px] tabular-nums">
                {subdomains.length}
              </span>
            </TabsTrigger>
            <TabsTrigger value="custom">
              Custom TLS Domains
              <span className="rounded-full bg-foreground/[0.08] px-1.5 py-0.5 font-mono text-[10px] tabular-nums">
                {domains.length}
              </span>
            </TabsTrigger>
          </TabsList>

          <div className="relative w-full sm:w-64">
            <MagnifyingGlassIcon className="pointer-events-none absolute top-1/2 left-3 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Filter domains…"
              className="h-9 w-full rounded-full border border-border/70 bg-card pr-3 pl-8 text-xs text-foreground placeholder:text-muted-foreground focus:border-ring focus:outline-none"
            />
          </div>
        </div>

        {/* Reserved Subdomains Tab */}
        <TabsContent value="subdomains" className="space-y-4">
          <Card className="border-border/60 bg-card/80 shadow-none">
            <CardContent className="p-4">
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  void handleReserveSubdomain();
                }}
                className="flex flex-col gap-3 sm:flex-row sm:items-end"
              >
                <div className="flex-1">
                  <TextInput
                    label="Reserve a stable subdomain"
                    value={newSub}
                    onChange={setNewSub}
                    placeholder="my-webhook-app"
                    hint="Lowercase letters, numbers, and hyphens. Stays permanently bound to your workspace."
                  />
                </div>
                <Button
                  type="submit"
                  disabled={!newSub.trim() || reservingSub}
                  className="shrink-0 sm:mb-[22px]"
                >
                  <PlusIcon className="size-4" />
                  {reservingSub ? "Reserving…" : "Reserve Subdomain"}
                </Button>
              </form>
            </CardContent>
          </Card>

          {filteredSubdomains.length === 0 ? (
            <EmptyState
              icon={<LinkSimpleIcon className="size-6" />}
              title={
                subdomains.length === 0
                  ? "No reserved subdomains yet"
                  : "No matching subdomains"
              }
              description={
                subdomains.length === 0
                  ? "Reserve a permanent subdomain so Stripe, GitHub, or Slack webhooks keep hitting the same URL every time you reconnect."
                  : `No subdomains matched "${search}".`
              }
            />
          ) : (
            <div className="divide-y divide-border/60 overflow-hidden rounded-2xl border border-border/60 bg-card">
              {filteredSubdomains.map((s, idx) => {
                const label = getSubdomainLabel(s);
                const slug = getSubdomainSlug(s);
                const id = String(s.id ?? slug ?? idx);
                const url = label.startsWith("http") ? label : `https://${label}`;
                const region = s.region ? String(s.region) : null;

                return (
                  <div
                    key={id}
                    className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5 transition-colors hover:bg-foreground/[0.02]"
                  >
                    <div className="flex min-w-0 items-center gap-3">
                      <div className="flex size-9 shrink-0 items-center justify-center rounded-xl bg-brand-accent/15 text-foreground">
                        <LinkSimpleIcon size={17} weight="duotone" />
                      </div>
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <span className="truncate font-mono text-[13px] font-semibold text-foreground">
                            {label}
                          </span>
                          <StatusBadge status="active" label="Reserved" />
                          {region && <Badge variant="outline">{region}</Badge>}
                        </div>
                        <p className="mt-0.5 font-mono text-[11px] text-muted-foreground">
                          telpora share 3000 --subdomain {slug}
                        </p>
                      </div>
                    </div>

                    <div className="flex items-center gap-1.5">
                      <Button
                        size="xs"
                        variant="outline"
                        onClick={() => copyText(url, "subdomain URL")}
                      >
                        <CopyIcon className="size-3.5" />
                        Copy URL
                      </Button>
                      <Button
                        size="xs"
                        variant="ghost"
                        onClick={() =>
                          copyText(`telpora share 3000 --subdomain ${slug}`, "CLI command")
                        }
                      >
                        Copy CLI
                      </Button>
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        title="Release subdomain"
                        onClick={() =>
                          setDeleteTarget({ kind: "subdomain", id, label })
                        }
                      >
                        <TrashIcon className="size-3.5 text-destructive" />
                      </Button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </TabsContent>

        {/* Custom TLS Domains Tab */}
        <TabsContent value="custom" className="space-y-4">
          <Card className="border-border/60 bg-card/80 shadow-none">
            <CardContent className="p-4">
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  void handleAddDomain();
                }}
                className="flex flex-col gap-3 sm:flex-row sm:items-end"
              >
                <div className="flex-1">
                  <TextInput
                    label="Bind a custom hostname"
                    value={newDomain}
                    onChange={setNewDomain}
                    placeholder="hooks.example.com"
                    hint="Point a CNAME record to your Telpora edge target to trigger automatic on-demand TLS."
                  />
                </div>
                <Button
                  type="submit"
                  disabled={!newDomain.trim() || addingDomain}
                  className="shrink-0 sm:mb-[22px]"
                >
                  <PlusIcon className="size-4" />
                  {addingDomain ? "Adding…" : "Add Domain"}
                </Button>
              </form>
            </CardContent>
          </Card>

          {filteredDomains.length === 0 ? (
            <EmptyState
              icon={<GlobeIcon className="size-6" />}
              title={
                domains.length === 0
                  ? "No custom TLS domains configured"
                  : "No matching custom domains"
              }
              description={
                domains.length === 0
                  ? "Attach your own hostname (like hooks.acme.dev) with zero-config Let's Encrypt TLS certificates."
                  : `No custom domains matched "${search}".`
              }
            />
          ) : (
            <div className="space-y-3">
              {filteredDomains.map((d, idx) => {
                const host = getDomainHost(d);
                const id = String(d.id ?? host ?? idx);
                const status = getDomainStatus(d);
                const cnameTarget = String(
                  d.cname_target ?? d.target ?? d.edge_host ?? "",
                );
                const txtRecord = d.txt_record ? String(d.txt_record) : null;
                const isVerifying = verifyingId === id;

                return (
                  <Card
                    key={id}
                    className="border-border/60 bg-card shadow-none transition-colors hover:border-border"
                  >
                    <CardContent className="space-y-3 p-4">
                      <div className="flex flex-wrap items-center justify-between gap-3">
                        <div className="flex min-w-0 items-center gap-3">
                          <div className="flex size-9 shrink-0 items-center justify-center rounded-xl bg-foreground/[0.06] text-foreground">
                            <GlobeIcon size={17} weight="duotone" />
                          </div>
                          <div className="min-w-0">
                            <div className="flex flex-wrap items-center gap-2">
                              <span className="truncate font-mono text-[13px] font-semibold text-foreground">
                                {host}
                              </span>
                              <StatusBadge
                                status={status}
                                label={
                                  status === "active"
                                    ? "TLS Verified"
                                    : status === "error"
                                      ? "Verification Failed"
                                      : "Pending DNS"
                                }
                              />
                            </div>
                            <p className="mt-0.5 text-[11px] text-muted-foreground">
                              {status === "active"
                                ? "On-demand TLS certificate active."
                                : "Add the DNS record below, then click Verify DNS."}
                            </p>
                          </div>
                        </div>

                        <div className="flex items-center gap-1.5">
                          <Button
                            size="xs"
                            variant="outline"
                            onClick={() => copyText(`https://${host}`, "domain URL")}
                          >
                            <CopyIcon className="size-3.5" />
                            Copy URL
                          </Button>
                          <Button
                            size="xs"
                            variant={status === "active" ? "ghost" : "default"}
                            disabled={isVerifying}
                            onClick={() => void handleVerifyDomain(id, host)}
                          >
                            <CheckCircleIcon className="size-3.5" />
                            {isVerifying ? "Verifying…" : "Verify DNS"}
                          </Button>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            title="Remove domain"
                            onClick={() =>
                              setDeleteTarget({ kind: "domain", id, label: host })
                            }
                          >
                            <TrashIcon className="size-3.5 text-destructive" />
                          </Button>
                        </div>
                      </div>

                      {status !== "active" && (cnameTarget || txtRecord) && (
                        <div className="rounded-xl border border-border/60 bg-background/60 p-3 text-xs">
                          <p className="mb-2 text-[11px] font-medium text-muted-foreground">
                            Required DNS Record
                          </p>
                          <div className="grid gap-2 font-mono text-[11px] sm:grid-cols-[72px_1fr_1fr_auto] sm:items-center">
                            <Badge variant="secondary" className="w-fit">
                              {cnameTarget ? "CNAME" : "TXT"}
                            </Badge>
                            <span className="truncate text-foreground">{host}</span>
                            <span className="truncate text-muted-foreground">
                              {cnameTarget || txtRecord}
                            </span>
                            <Button
                              size="xs"
                              variant="ghost"
                              onClick={() =>
                                copyText(cnameTarget || txtRecord || "", "DNS target")
                              }
                            >
                              <CopyIcon className="size-3" />
                              Copy
                            </Button>
                          </div>
                        </div>
                      )}
                    </CardContent>
                  </Card>
                );
              })}
            </div>
          )}
        </TabsContent>
      </Tabs>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
        title={
          deleteTarget?.kind === "subdomain"
            ? "Release reserved subdomain?"
            : "Remove custom domain?"
        }
        description={
          deleteTarget
            ? `"${deleteTarget.label}" will be immediately detached from your profile and may become available to others.`
            : ""
        }
        confirmLabel={deleteTarget?.kind === "subdomain" ? "Release" : "Remove"}
        variant="destructive"
        onConfirm={() => void handleConfirmDelete()}
      />
    </div>
  );
}
