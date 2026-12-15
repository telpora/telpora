import { useEffect, useMemo, useState } from "react";
import {
  ArrowClockwiseIcon,
  ArrowRightIcon,
  ArrowSquareOutIcon,
  CaretLeftIcon,
  CaretRightIcon,
  CpuIcon,
  FolderOpenIcon,
  LightningIcon,
  PlugsConnectedIcon,
  PlusIcon,
  QrCodeIcon,
  SlidersHorizontalIcon,
  StopCircleIcon,
  TrashIcon,
  WaveformIcon,
} from "@phosphor-icons/react";
import type { CapturedExchange, DiscoveredService, ManagedTunnel } from "@telpora/shared";
import {
  AlertBanner,
  Badge,
  Button,
  CopyButton,
  EmptyState,
  FeatureIllustration,
  FilterGroup,
  Input,
  InputGroup,
  InputGroupActions,
  KeyValueList,
  MasterDetailLayout,
  MethodBadge,
  ProtocolBadge,
  ResourceList,
  ResourceRow,
  SearchInput,
  SectionCard,
  StatusBadge,
  StatusDot,
  Switch,
  UnderlineTabs,
  cn,
  toast,
} from "@telpora/ui";
import { formatDuration } from "../lib/format";
import { ipc, openExternalUrl, pickFolderDialog } from "../lib/ipc";
import { isWindows } from "../lib/platform";
import {
  loadRecentFolders,
  recordRecentFolder,
  removeRecentFolder,
  subscribeRecentFolders,
  type RecentStaticFolder,
} from "../lib/recent-folders";

export type TunnelsMainTab = "active" | "detected" | "folders";

export interface TunnelsPageProps {
  tunnels: ManagedTunnel[];
  entries: CapturedExchange[];
  services: DiscoveredService[];
  selectedTunnelId?: string | null;
  initialTab?: TunnelsMainTab;
  onSelectTunnel: (id: string | null) => void;
  onNewTunnel: (mode?: "http" | "static" | "tcp", target?: string) => void;
  onRefreshServices: () => void;
  onStopTunnel: (id: string) => Promise<void>;
  onStopAll: () => Promise<void>;
  onTunnelStarted: (tunnel: ManagedTunnel) => void;
  onInspectTunnel: (scopeKey: string, entryId?: string | null) => void;
  onShowQr: (url: string, label: string) => void;
}

type DetailTab = "traffic" | "routing" | "overview";

const PAGE_SIZE = 8;

function tunnelTone(status: string) {
  if (status === "connected") return "active" as const;
  if (status === "reconnecting") return "warning" as const;
  return "inactive" as const;
}

function formatSourceLabel(source: string): string {
  const clean = source.trim();
  if (!clean) return "Local";
  return clean
    .replace(/[_-]+/g, " ")
    .replace(/\b\w/g, (c) => c.toUpperCase());
}

function formatLastShared(ts: number): string {
  const diff = Math.max(0, Date.now() - ts);
  const mins = Math.floor(diff / 60_000);
  if (mins < 1) return "Just now";
  if (mins < 60) return `${mins}m ago`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}h ago`;
  const days = Math.floor(hrs / 24);
  return `${days}d ago`;
}

export function TunnelsPage({
  tunnels,
  entries,
  services,
  selectedTunnelId,
  initialTab = "active",
  onSelectTunnel,
  onNewTunnel,
  onRefreshServices,
  onStopTunnel,
  onStopAll,
  onTunnelStarted,
  onInspectTunnel,
  onShowQr,
}: TunnelsPageProps) {
  const [mainTab, setMainTab] = useState<TunnelsMainTab>(initialTab);
  const [query, setQuery] = useState("");
  const [tab, setTab] = useState<DetailTab>("traffic");

  // Detected Services discovery state + pagination
  const [svcQuery, setSvcQuery] = useState("");
  const [svcSource, setSvcSource] = useState("all");
  const [svcPage, setSvcPage] = useState(1);
  const [scanning, setScanning] = useState(false);
  const [exposingSvcId, setExposingSvcId] = useState<string | null>(null);

  // Remembered Static Folders state + pagination
  const [recentFolders, setRecentFolders] = useState<RecentStaticFolder[]>(() =>
    loadRecentFolders(),
  );
  const [folderInput, setFolderInput] = useState("");
  const [folderSpa, setFolderSpa] = useState(true);
  const [folderQuery, setFolderQuery] = useState("");
  const [folderPage, setFolderPage] = useState(1);
  const [sharingPath, setSharingPath] = useState<string | null>(null);

  useEffect(() => {
    setMainTab(initialTab);
  }, [initialTab]);

  useEffect(() => {
    return subscribeRecentFolders(() => setRecentFolders(loadRecentFolders()));
  }, []);

  // Reset pagination whenever filters change
  useEffect(() => {
    setSvcPage(1);
  }, [svcQuery, svcSource]);

  useEffect(() => {
    setFolderPage(1);
  }, [folderQuery]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return tunnels;
    return tunnels.filter(
      (t) =>
        t.name.toLowerCase().includes(q) ||
        t.local_target.toLowerCase().includes(q) ||
        t.public_urls.some((u) => u.toLowerCase().includes(q)),
    );
  }, [tunnels, query]);

  useEffect(() => {
    if (filtered.length === 0) return;
    if (!selectedTunnelId || !filtered.some((t) => t.id === selectedTunnelId)) {
      onSelectTunnel(filtered[0].id);
    }
  }, [filtered, selectedTunnelId, onSelectTunnel]);

  const active = filtered.find((t) => t.id === selectedTunnelId) ?? filtered[0] ?? null;

  const tunnelEntries = useMemo(() => {
    if (!active) return [];
    return entries.filter((e) => e.scope_key === active.scope_key).slice(0, 60);
  }, [entries, active]);

  // Detected Services source groups & pagination
  const sourceCategories = useMemo(() => {
    const counts = new Map<string, number>();
    for (const s of services) {
      const key = (s.source || "local").toLowerCase();
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
    return [
      { id: "all", label: "All Sources", count: services.length },
      ...Array.from(counts.entries())
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([id, count]) => ({ id, label: formatSourceLabel(id), count })),
    ];
  }, [services]);

  const filteredServices = useMemo(() => {
    const q = svcQuery.trim().toLowerCase();
    return services.filter((svc) => {
      const srcKey = (svc.source || "local").toLowerCase();
      if (svcSource !== "all" && srcKey !== svcSource) return false;
      if (!q) return true;
      return `${svc.name} ${svc.source} ${svc.port ?? ""} ${svc.target_url} ${svc.hint ?? ""}`
        .toLowerCase()
        .includes(q);
    });
  }, [services, svcQuery, svcSource]);

  const svcTotalPages = Math.max(1, Math.ceil(filteredServices.length / PAGE_SIZE));
  const safeSvcPage = Math.min(svcPage, svcTotalPages);
  const pagedServices = useMemo(
    () =>
      filteredServices.slice((safeSvcPage - 1) * PAGE_SIZE, safeSvcPage * PAGE_SIZE),
    [filteredServices, safeSvcPage],
  );

  // Filtered & paginated Static Folders
  const filteredFolders = useMemo(() => {
    const q = folderQuery.trim().toLowerCase();
    if (!q) return recentFolders;
    return recentFolders.filter(
      (f) => f.name.toLowerCase().includes(q) || f.path.toLowerCase().includes(q),
    );
  }, [recentFolders, folderQuery]);

  const folderTotalPages = Math.max(1, Math.ceil(filteredFolders.length / PAGE_SIZE));
  const safeFolderPage = Math.min(folderPage, folderTotalPages);
  const pagedFolders = useMemo(
    () =>
      filteredFolders.slice((safeFolderPage - 1) * PAGE_SIZE, safeFolderPage * PAGE_SIZE),
    [filteredFolders, safeFolderPage],
  );

  const findMatchingTunnel = (svc: DiscoveredService): ManagedTunnel | undefined =>
    tunnels.find(
      (t) =>
        (svc.port != null &&
          (t.local_target.endsWith(`:${svc.port}`) || t.local_target === String(svc.port))) ||
        t.local_target === svc.target_url,
    );

  const handleExposeService = async (svc: DiscoveredService) => {
    setExposingSvcId(svc.id);
    try {
      const targetUrl = svc.port ? `127.0.0.1:${svc.port}` : svc.target_url;
      const tunnel = await ipc.startHttpTunnel({
        name: svc.name.toLowerCase().replace(/[^a-z0-9-]+/g, "-"),
        target: targetUrl,
      });
      toast.success(`Exposed ${svc.name} → ${tunnel.public_urls[0] ?? ""}`);
      onTunnelStarted(tunnel);
      setMainTab("active");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setExposingSvcId(null);
    }
  };

  const handleShareFolder = async (
    path: string,
    opts?: { name?: string; spa?: boolean; dirListing?: boolean },
  ) => {
    const clean = path.trim();
    if (!clean) {
      toast.error("Choose a folder path to share.");
      return;
    }
    setSharingPath(clean);
    try {
      const spa = opts?.spa ?? folderSpa;
      const dirListing = opts?.dirListing ?? false;
      const tunnel = await ipc.startStaticFolderTunnel({
        folder_path: clean,
        name: opts?.name ?? null,
        spa,
        dir_listing: dirListing,
      });
      setRecentFolders(recordRecentFolder(clean, { name: opts?.name, spa, dirListing }));
      toast.success(`Shared ${tunnel.public_urls[0] ?? tunnel.name}`);
      onTunnelStarted(tunnel);
      setMainTab("active");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setSharingPath(null);
    }
  };

  const handleBrowseNewFolder = async () => {
    const picked = await pickFolderDialog("Choose static folder to share");
    if (picked) {
      setFolderInput(picked);
    }
  };

  const primaryUrl = active?.public_urls[0] ?? "";

  return (
    <div className="telpora-view-enter flex min-h-0 flex-1 flex-col overflow-hidden">
      {/* Top Mode Switcher Bar */}
      <div className="shrink-0 px-5 pt-3">
        <UnderlineTabs
          value={mainTab}
          onValueChange={(v) => setMainTab(v as TunnelsMainTab)}
          items={[
            {
              id: "active",
              label: "Active Tunnels",
              icon: <PlugsConnectedIcon weight={mainTab === "active" ? "duotone" : "regular"} />,
              count: tunnels.length,
            },
            {
              id: "detected",
              label: "Detected Services",
              icon: <CpuIcon weight={mainTab === "detected" ? "duotone" : "regular"} />,
              count: services.length,
            },
            {
              id: "folders",
              label: "Static Folders",
              icon: <FolderOpenIcon weight={mainTab === "folders" ? "duotone" : "regular"} />,
              count: recentFolders.length,
            },
          ]}
          trailing={
            <div className="flex items-center gap-1.5">
              {mainTab === "detected" ? (
                <Button
                  size="xs"
                  variant="outline"
                  disabled={scanning}
                  onClick={() => {
                    setScanning(true);
                    onRefreshServices();
                    setTimeout(() => setScanning(false), 400);
                  }}
                >
                  <ArrowClockwiseIcon size={13} className={scanning ? "animate-spin" : undefined} />
                  Rescan
                </Button>
              ) : null}
              <Button size="xs" onClick={() => onNewTunnel("http", "3000")}>
                <PlusIcon size={13} />
                New Tunnel
              </Button>
            </div>
          }
        />
      </div>

      {/* Tab 1: Active Tunnels Master-Detail */}
      {mainTab === "active" ? (
        tunnels.length === 0 ? (
          <div className="flex flex-1 items-center justify-center p-8">
            <EmptyState
              illustration={<FeatureIllustration name="tunnels" size="lg" />}
              title="No active tunnels"
              description="Expose a local HTTP service, remembered static folder, or TCP port to get a live public URL."
              action={
                <div className="flex flex-wrap items-center justify-center gap-2">
                  <Button size="sm" onClick={() => onNewTunnel("http", "3000")}>
                    <PlusIcon size={14} />
                    New Tunnel
                  </Button>
                  {services.length > 0 ? (
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => setMainTab("detected")}
                    >
                      Detected Services ({services.length})
                    </Button>
                  ) : null}
                  {recentFolders.length > 0 ? (
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => setMainTab("folders")}
                    >
                      Static Folders ({recentFolders.length})
                    </Button>
                  ) : null}
                </div>
              }
            />
          </div>
        ) : (
          <MasterDetailLayout
            masterWidth="sm"
            master={
              <>
                <div className="flex items-center gap-2 border-b border-border-subtle p-3">
                  <SearchInput
                    value={query}
                    onChange={setQuery}
                    placeholder="Filter tunnels…"
                    wrapperClassName="flex-1"
                    className="h-8 rounded-lg text-xs"
                  />
                  <Button
                    size="icon-sm"
                    variant="outline"
                    title="New Tunnel"
                    onClick={() => onNewTunnel("http", "3000")}
                  >
                    <PlusIcon size={14} />
                  </Button>
                </div>

                <div className="min-h-0 flex-1 overflow-y-auto">
                  {filtered.length === 0 ? (
                    <div className="px-4 py-8 text-center text-xs text-text-muted">
                      No tunnels match “{query}”.
                    </div>
                  ) : (
                    <ResourceList contained={false}>
                      {filtered.map((tunnel) => {
                        const selected = active?.id === tunnel.id;
                        return (
                          <ResourceRow
                            key={tunnel.id}
                            active={selected}
                            onClick={() => onSelectTunnel(tunnel.id)}
                            className="[&>div]:px-3.5 [&>div]:py-2.5"
                            title={
                              <span className="flex min-w-0 items-center gap-2 text-[13px] font-medium">
                                <StatusDot status={tunnelTone(tunnel.status)} />
                                <span className="truncate">{tunnel.name}</span>
                              </span>
                            }
                            subtitle={
                              <span className="truncate font-mono text-[11px]">
                                {tunnel.local_target}
                              </span>
                            }
                            status={<ProtocolBadge protocol={tunnel.kind} />}
                          />
                        );
                      })}
                    </ResourceList>
                  )}
                </div>

                {tunnels.length > 1 ? (
                  <div className="border-t border-border-subtle p-2.5">
                    <Button
                      variant="ghost"
                      size="xs"
                      className="w-full justify-center text-text-secondary hover:bg-destructive-soft hover:text-destructive"
                      onClick={() => void onStopAll()}
                    >
                      Stop all ({tunnels.length})
                    </Button>
                  </div>
                ) : null}
              </>
            }
            detail={
              active ? (
                <>
                  {/* Detail Header */}
                  <div className="flex flex-wrap items-start justify-between gap-4 px-5 pt-5 pb-4">
                    <div className="min-w-0 space-y-1.5">
                      <div className="flex flex-wrap items-center gap-2">
                        <StatusDot
                          status={tunnelTone(active.status)}
                          pulse={active.status === "connected"}
                        />
                        <h2 className="truncate text-[17px] font-semibold tracking-tight text-text-heading">
                          {active.name}
                        </h2>
                        <ProtocolBadge protocol={active.kind} />
                        {active.origin === "mcp" ? <ProtocolBadge protocol="MCP" /> : null}
                        {active.region ? (
                          <Badge variant="outline" className="font-mono text-[10.5px]">
                            {active.region}
                          </Badge>
                        ) : null}
                      </div>
                      {primaryUrl ? (
                        <div className="flex items-center gap-1.5 font-mono text-xs text-text-secondary">
                          <span className="selectable truncate text-text-title">{primaryUrl}</span>
                          <CopyButton value={primaryUrl} size="icon-xs" />
                        </div>
                      ) : null}
                    </div>

                    <div className="flex shrink-0 items-center gap-1.5">
                      {primaryUrl && primaryUrl.startsWith("http") ? (
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() => void openExternalUrl(primaryUrl)}
                        >
                          <ArrowSquareOutIcon size={14} />
                          Open
                        </Button>
                      ) : null}
                      {primaryUrl ? (
                        <Button
                          size="icon-sm"
                          variant="outline"
                          title="Show QR code"
                          onClick={() => onShowQr(primaryUrl, active.name)}
                        >
                          <QrCodeIcon size={15} />
                        </Button>
                      ) : null}
                      <Button
                        size="sm"
                        variant="outline"
                        className="text-destructive hover:bg-destructive-soft hover:text-destructive"
                        onClick={() => void onStopTunnel(active.id)}
                      >
                        <StopCircleIcon size={14} />
                        Stop
                      </Button>
                    </div>
                  </div>

                  {/* Underline Detail Tabs */}
                  <div className="px-5">
                    <UnderlineTabs
                      value={tab}
                      onValueChange={(v) => setTab(v as DetailTab)}
                      items={[
                        {
                          id: "traffic",
                          label: "Live Traffic",
                          count: active.kind !== "tcp" ? tunnelEntries.length : undefined,
                        },
                        { id: "routing", label: "Routing & Endpoints" },
                        { id: "overview", label: "Details" },
                      ]}
                      trailing={
                        active.kind !== "tcp" ? (
                          <Button
                            size="xs"
                            variant="ghost"
                            onClick={() => onInspectTunnel(active.scope_key)}
                          >
                            <WaveformIcon size={13} />
                            Open in Traffic
                          </Button>
                        ) : undefined
                      }
                    />
                  </div>

                  {/* Tab Body */}
                  <div className="min-h-0 flex-1 overflow-y-auto p-5">
                    {tab === "traffic" ? (
                      active.kind === "tcp" ? (
                        <div className="rounded-xl bg-card-nested p-8 text-center text-xs text-text-secondary">
                          Raw TCP streams are forwarded directly without HTTP inspection.
                        </div>
                      ) : tunnelEntries.length === 0 ? (
                        <div className="rounded-xl bg-card-nested p-8 text-center text-xs text-text-secondary">
                          Waiting for requests to{" "}
                          <code className="font-mono text-text-heading">{primaryUrl}</code>…
                        </div>
                      ) : (
                        <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
                          {tunnelEntries.map((entry) => (
                            <button
                              key={entry.id}
                              type="button"
                              onClick={() => onInspectTunnel(active.scope_key, entry.id)}
                              className="flex w-full items-center justify-between gap-3 px-4 py-2.5 text-left text-xs transition-colors hover:bg-surface-hover"
                            >
                              <div className="flex min-w-0 items-center gap-2.5">
                                <span
                                  className={cn(
                                    "w-9 shrink-0 font-mono text-xs font-semibold tabular-nums",
                                    (entry.status ?? 0) >= 500
                                      ? "text-destructive"
                                      : (entry.status ?? 0) >= 400
                                        ? "text-warning"
                                        : "text-success",
                                  )}
                                >
                                  {entry.status ?? "···"}
                                </span>
                                <MethodBadge method={entry.method} />
                                <span className="truncate font-mono text-text-heading">
                                  {entry.path}
                                </span>
                                {entry.decoded_webhook ? (
                                  <Badge
                                    variant="secondary"
                                    className="hidden shrink-0 text-[10.5px] sm:inline-flex"
                                  >
                                    {entry.decoded_webhook.provider}
                                  </Badge>
                                ) : null}
                              </div>
                              <span className="shrink-0 font-mono text-[11px] text-text-muted tabular-nums">
                                {formatDuration(entry.duration_ms)}
                              </span>
                            </button>
                          ))}
                        </div>
                      )
                    ) : tab === "routing" ? (
                      <div className="space-y-4">
                        <KeyValueList
                          variant="nested"
                          items={[
                            {
                              label: "Local Target",
                              value: active.local_target,
                              mono: true,
                              copyValue: active.local_target,
                            },
                            ...active.public_urls.map((url, idx) => ({
                              label: idx === 0 ? "Primary Public URL" : `Public URL #${idx + 1}`,
                              value: url,
                              mono: true,
                              copyValue: url,
                            })),
                          ]}
                        />

                        {active.path_routes.length > 0 ? (
                          <div className="space-y-2">
                            <p className="text-[11px] font-semibold tracking-wider text-text-hint uppercase">
                              Path Prefix Routes
                            </p>
                            <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
                              {active.path_routes.map((route) => (
                                <div
                                  key={route}
                                  className="flex items-center justify-between gap-2 px-4 py-2.5 font-mono text-xs text-text-heading"
                                >
                                  <span className="truncate">{route}</span>
                                  <CopyButton value={route} size="icon-xs" />
                                </div>
                              ))}
                            </div>
                          </div>
                        ) : null}
                      </div>
                    ) : (
                      <div className="space-y-4">
                        {active.last_error ? (
                          <AlertBanner
                            variant="destructive"
                            title="Last tunnel error"
                            description={active.last_error}
                          />
                        ) : null}

                        <KeyValueList
                          variant="nested"
                          items={[
                            { label: "Connection Profile", value: active.profile },
                            {
                              label: "Protocol",
                              value: <ProtocolBadge protocol={active.kind} />,
                            },
                            {
                              label: "Status",
                              value: (
                                <StatusBadge
                                  status={tunnelTone(active.status)}
                                  label={active.status}
                                />
                              ),
                            },
                            ...(active.region
                              ? [{ label: "Edge Region", value: active.region, mono: true }]
                              : []),
                            {
                              label: "Origin",
                              value:
                                active.origin === "mcp" ? "AI Tool (MCP)" : "Desktop / CLI",
                            },
                            {
                              label: "Started",
                              value: new Date(active.started_at_unix_ms).toLocaleTimeString(),
                              mono: true,
                            },
                            ...(active.expires_at_unix_ms
                              ? [
                                  {
                                    label: "Auto-Closes",
                                    value: new Date(
                                      active.expires_at_unix_ms,
                                    ).toLocaleTimeString(),
                                    mono: true,
                                  },
                                ]
                              : []),
                          ]}
                        />
                      </div>
                    )}
                  </div>
                </>
              ) : null
            }
          />
        )
      ) : mainTab === "detected" ? (
        /* Tab 2: Detected Local Services with Source Filter & Pagination */
        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-5">
          <div className="mx-auto max-w-[1040px] space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <FilterGroup
                ariaLabel="Filter detected services by source"
                value={svcSource}
                onValueChange={setSvcSource}
                items={sourceCategories}
              />
              <SearchInput
                value={svcQuery}
                onChange={setSvcQuery}
                placeholder="Search service, port, or framework…"
                wrapperClassName="w-full sm:w-72"
              />
            </div>

            <SectionCard
              flush
              icon={<CpuIcon weight="duotone" />}
              title="Detected Local Services"
              description="Local dev servers and containers running on this machine."
              badge={
                <Badge variant="secondary" className="font-mono text-[11px] tabular-nums">
                  {filteredServices.length} found
                </Badge>
              }
            >
              {pagedServices.length === 0 ? (
                <div className="p-8">
                  <EmptyState
                    compact
                    filtered={svcSource !== "all" || Boolean(svcQuery.trim())}
                    illustration={<FeatureIllustration name="tunnels" size="md" />}
                    title={
                      svcSource !== "all" || svcQuery.trim()
                        ? "No matching services"
                        : "No local services detected"
                    }
                    description={
                      svcSource !== "all" || svcQuery.trim()
                        ? "Adjust your source filter or search term."
                        : "Start a local dev server (Vite, Next.js, Laravel, Docker) and click Rescan to expose it in one click."
                    }
                    action={
                      svcSource !== "all" || svcQuery.trim() ? (
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() => {
                            setSvcSource("all");
                            setSvcQuery("");
                          }}
                        >
                          Clear filters
                        </Button>
                      ) : (
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() => onRefreshServices()}
                        >
                          <ArrowClockwiseIcon size={14} />
                          Rescan
                        </Button>
                      )
                    }
                  />
                </div>
              ) : (
                <ResourceList contained={false}>
                  {pagedServices.map((svc) => {
                    const matched = findMatchingTunnel(svc);
                    const targetLabel = svc.port ? `localhost:${svc.port}` : svc.target_url;
                    return (
                      <ResourceRow
                        key={svc.id}
                        leading={
                          <StatusDot
                            status={matched ? "active" : "info"}
                            pulse={Boolean(matched)}
                          />
                        }
                        title={
                          <>
                            <span className="truncate">{svc.name}</span>
                            {svc.source ? (
                              <Badge variant="secondary" className="font-mono text-[10.5px]">
                                {formatSourceLabel(svc.source)}
                              </Badge>
                            ) : null}
                            {svc.port ? (
                              <Badge variant="outline" className="font-mono text-[10.5px]">
                                :{svc.port}
                              </Badge>
                            ) : null}
                          </>
                        }
                        subtitle={
                          <span className="font-mono">
                            {targetLabel}
                            {svc.hint ? ` · ${svc.hint}` : ""}
                          </span>
                        }
                        actions={
                          <div className="flex items-center gap-1.5">
                            {matched ? (
                              <Button
                                size="xs"
                                variant="ghost"
                                className="text-success hover:bg-success-soft hover:text-success"
                                onClick={() => {
                                  onSelectTunnel(matched.id);
                                  setMainTab("active");
                                }}
                              >
                                Exposed
                                <ArrowRightIcon size={12} />
                              </Button>
                            ) : (
                              <>
                                <Button
                                  size="icon-xs"
                                  variant="ghost"
                                  title="Configure advanced tunnel options"
                                  onClick={() =>
                                    onNewTunnel(
                                      "http",
                                      svc.port ? String(svc.port) : svc.target_url,
                                    )
                                  }
                                >
                                  <SlidersHorizontalIcon size={14} />
                                </Button>
                                <Button
                                  size="xs"
                                  variant="outline"
                                  disabled={exposingSvcId === svc.id}
                                  onClick={() => void handleExposeService(svc)}
                                >
                                  <LightningIcon size={12} weight="fill" />
                                  {exposingSvcId === svc.id ? "Starting…" : "Expose"}
                                </Button>
                              </>
                            )}
                          </div>
                        }
                      />
                    );
                  })}
                </ResourceList>
              )}
            </SectionCard>

            {svcTotalPages > 1 ? (
              <div className="flex items-center justify-between rounded-2xl bg-card px-5 py-3 text-xs text-text-secondary">
                <span className="tabular-nums">
                  Showing{" "}
                  <strong className="text-text-heading">
                    {(safeSvcPage - 1) * PAGE_SIZE + 1}–
                    {Math.min(safeSvcPage * PAGE_SIZE, filteredServices.length)}
                  </strong>{" "}
                  of <strong className="text-text-heading">{filteredServices.length}</strong>{" "}
                  services
                </span>
                <div className="flex items-center gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={safeSvcPage <= 1}
                    onClick={() => setSvcPage((p) => Math.max(1, p - 1))}
                  >
                    <CaretLeftIcon size={14} />
                    Previous
                  </Button>
                  <span className="px-1 font-mono text-[11px] text-text-muted tabular-nums">
                    {safeSvcPage} / {svcTotalPages}
                  </span>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={safeSvcPage >= svcTotalPages}
                    onClick={() => setSvcPage((p) => Math.min(svcTotalPages, p + 1))}
                  >
                    Next
                    <CaretRightIcon size={14} />
                  </Button>
                </div>
              </div>
            ) : null}
          </div>
        </div>
      ) : (
        /* Tab 3: Remembered Static Folders */
        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-5">
          <div className="mx-auto max-w-[1040px] space-y-5">
            {/* Share a New Static Folder with Connected InputGroup */}
            <SectionCard
              icon={<FolderOpenIcon weight="duotone" />}
              iconTone="accent"
              title="Share a Static Folder"
              description="Serve any local build output (dist, build, public) over HTTPS. Shared folders are remembered below for 1-click re-sharing."
              actions={
                <label className="flex cursor-pointer items-center gap-2 text-xs text-text-secondary select-none">
                  <span>SPA Fallback</span>
                  <Switch size="sm" checked={folderSpa} onCheckedChange={setFolderSpa} />
                </label>
              }
            >
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  void handleShareFolder(folderInput, { spa: folderSpa });
                }}
              >
                <InputGroup>
                  <Input
                    type="text"
                    value={folderInput}
                    onChange={(e) => setFolderInput(e.target.value)}
                    placeholder={
                      isWindows ? "C:\\Projects\\my-app\\dist" : "/Users/you/projects/my-app/dist"
                    }
                    className="font-mono text-[13px]"
                  />
                  <InputGroupActions>
                    <Button
                      type="button"
                      size="xs"
                      variant="secondary"
                      onClick={() => void handleBrowseNewFolder()}
                    >
                      <FolderOpenIcon size={14} />
                      Browse…
                    </Button>
                    <button
                      type="submit"
                      disabled={sharingPath !== null || !folderInput.trim()}
                      className="flex h-8 shrink-0 items-center gap-1.5 rounded-lg bg-brand-accent px-3.5 text-xs font-semibold text-brand-accent-foreground transition-all hover:brightness-95 disabled:opacity-50"
                    >
                      <LightningIcon size={13} weight="fill" />
                      <span>{sharingPath === folderInput.trim() ? "Sharing…" : "Share"}</span>
                    </button>
                  </InputGroupActions>
                </InputGroup>
              </form>
            </SectionCard>

            {recentFolders.length > 0 ? (
              <div className="flex justify-end">
                <SearchInput
                  value={folderQuery}
                  onChange={setFolderQuery}
                  placeholder="Filter remembered folders…"
                  wrapperClassName="w-full sm:w-72"
                />
              </div>
            ) : null}

            <SectionCard
              flush
              icon={<FolderOpenIcon weight="duotone" />}
              title="Remembered Static Folders"
              description="Folders you have shared previously on this machine."
              badge={
                <Badge variant="secondary" className="font-mono text-[11px] tabular-nums">
                  {filteredFolders.length} saved
                </Badge>
              }
            >
              {pagedFolders.length === 0 ? (
                <div className="p-8">
                  <EmptyState
                    compact
                    filtered={Boolean(folderQuery.trim())}
                    illustration={<FeatureIllustration name="tunnels" size="md" />}
                    title={
                      folderQuery.trim()
                        ? "No matching folders"
                        : "No remembered static folders yet"
                    }
                    description={
                      folderQuery.trim()
                        ? "Try a different folder name or path."
                        : "Choose a local folder above or drop a folder onto the menu bar popover — Telpora remembers it here for instant re-sharing."
                    }
                    action={
                      folderQuery.trim() ? (
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() => setFolderQuery("")}
                        >
                          Clear search
                        </Button>
                      ) : (
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() => void handleBrowseNewFolder()}
                        >
                          <FolderOpenIcon size={14} />
                          Browse Folder…
                        </Button>
                      )
                    }
                  />
                </div>
              ) : (
                <ResourceList contained={false}>
                  {pagedFolders.map((folder) => {
                    const liveTunnel = tunnels.find(
                      (t) => t.kind === "static_folder" && t.local_target === folder.path,
                    );
                    return (
                      <ResourceRow
                        key={folder.path}
                        leading={
                          <FolderOpenIcon
                            size={17}
                            weight="duotone"
                            className={
                              liveTunnel
                                ? "text-foreground dark:text-brand-accent"
                                : "text-text-secondary"
                            }
                          />
                        }
                        title={
                          <>
                            <span className="truncate">{folder.name}</span>
                            {folder.spa ? (
                              <Badge variant="secondary" className="text-[10px]">
                                SPA
                              </Badge>
                            ) : null}
                            {folder.dirListing ? (
                              <Badge variant="outline" className="text-[10px]">
                                Dir Listing
                              </Badge>
                            ) : null}
                          </>
                        }
                        subtitle={
                          <>
                            <span className="truncate font-mono">{folder.path}</span>
                            <span>·</span>
                            <span>Shared {formatLastShared(folder.lastUsedAt)}</span>
                          </>
                        }
                        actions={
                          <div className="flex items-center gap-1.5">
                            <CopyButton value={folder.path} size="icon-xs" />
                            {liveTunnel ? (
                              <Button
                                size="xs"
                                variant="ghost"
                                className="text-success hover:bg-success-soft hover:text-success"
                                onClick={() => {
                                  onSelectTunnel(liveTunnel.id);
                                  setMainTab("active");
                                }}
                              >
                                Live
                                <ArrowRightIcon size={12} />
                              </Button>
                            ) : (
                              <>
                                <Button
                                  size="icon-xs"
                                  variant="ghost"
                                  title="Configure folder tunnel"
                                  onClick={() => onNewTunnel("static", folder.path)}
                                >
                                  <SlidersHorizontalIcon size={14} />
                                </Button>
                                <Button
                                  size="xs"
                                  variant="outline"
                                  disabled={sharingPath === folder.path}
                                  onClick={() =>
                                    void handleShareFolder(folder.path, {
                                      name: folder.name,
                                      spa: folder.spa,
                                      dirListing: folder.dirListing,
                                    })
                                  }
                                >
                                  <LightningIcon size={12} weight="fill" />
                                  {sharingPath === folder.path ? "Sharing…" : "Share"}
                                </Button>
                              </>
                            )}
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              title="Remove from history"
                              className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                              onClick={() => setRecentFolders(removeRecentFolder(folder.path))}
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

            {folderTotalPages > 1 ? (
              <div className="flex items-center justify-between rounded-2xl bg-card px-5 py-3 text-xs text-text-secondary">
                <span className="tabular-nums">
                  Page <strong className="text-text-heading">{safeFolderPage}</strong> of{" "}
                  <strong className="text-text-heading">{folderTotalPages}</strong>
                </span>
                <div className="flex items-center gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={safeFolderPage <= 1}
                    onClick={() => setFolderPage((p) => Math.max(1, p - 1))}
                  >
                    <CaretLeftIcon size={14} />
                    Previous
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={safeFolderPage >= folderTotalPages}
                    onClick={() => setFolderPage((p) => Math.min(folderTotalPages, p + 1))}
                  >
                    Next
                    <CaretRightIcon size={14} />
                  </Button>
                </div>
              </div>
            ) : null}
          </div>
        </div>
      )}
    </div>
  );
}
