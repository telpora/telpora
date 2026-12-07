import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ArrowsClockwiseIcon,
  CopyIcon,
  DatabaseIcon,
  HardDrivesIcon,
  MagnifyingGlassIcon,
  PlugsConnectedIcon,
  PlusIcon,
  TerminalWindowIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import {
  Badge,
  Button,
  Card,
  CardContent,
  ConfirmDialog,
  EmptyState,
  NumberInput,
  PageHeader,
  StatusBadge,
  toast,
} from "@telpora/ui";
import type { ProfileSnapshot } from "@telpora/shared";
import { extractArray } from "../lib/format";
import { ipc } from "../lib/ipc";

interface PortsPageProps {
  activeSnapshot: ProfileSnapshot | null;
  onStartTcpTunnel?: (localTarget?: string) => void;
}

const TCP_PRESETS = [
  { label: "PostgreSQL", localPort: "127.0.0.1:5432", hint: "5432" },
  { label: "Redis", localPort: "127.0.0.1:6379", hint: "6379" },
  { label: "MySQL", localPort: "127.0.0.1:3306", hint: "3306" },
  { label: "SSH", localPort: "127.0.0.1:22", hint: "22" },
] as const;

function getPortNumber(p: Record<string, unknown>): string {
  return String(p.port ?? p.remote_port ?? "");
}

function getPortEndpoint(p: Record<string, unknown>): string {
  const port = getPortNumber(p);
  const host = p.host ?? p.edge_host ?? p.endpoint_host;
  if (host) {
    return `${String(host)}:${port}`;
  }
  return `Port ${port}`;
}

export function PortsPage({ activeSnapshot, onStartTcpTunnel }: PortsPageProps) {
  const activeProfileName = activeSnapshot?.profile.name ?? null;
  const [tcpPorts, setTcpPorts] = useState<Array<Record<string, unknown>>>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [search, setSearch] = useState("");

  const [requestedPort, setRequestedPort] = useState<number | "">("");
  const [allocating, setAllocating] = useState(false);
  const [selectedPreset, setSelectedPreset] = useState<string>("127.0.0.1:5432");

  const [deleteTarget, setDeleteTarget] = useState<{
    id: string;
    label: string;
  } | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const tcps = await ipc.listTcpPorts(activeProfileName).catch(() => []);
      setTcpPorts(extractArray(tcps));
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  }, [activeProfileName]);

  useEffect(() => {
    void load();
  }, [load]);

  const filteredPorts = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return tcpPorts;
    return tcpPorts.filter((p) =>
      `${getPortEndpoint(p)} ${String(p.region ?? "")}`.toLowerCase().includes(q),
    );
  }, [tcpPorts, search]);

  const activeRegions = useMemo(() => {
    const set = new Set<string>();
    for (const p of tcpPorts) {
      if (p.region) set.add(String(p.region));
    }
    return set.size;
  }, [tcpPorts]);

  const handleAllocate = async () => {
    setAllocating(true);
    try {
      await ipc.reserveTcpPort(
        typeof requestedPort === "number" ? requestedPort : null,
        activeProfileName,
      );
      setRequestedPort("");
      toast.success("Dedicated TCP port allocated");
      await load();
    } catch (err) {
      toast.error(String(err));
    } finally {
      setAllocating(false);
    }
  };

  const handleConfirmRelease = async () => {
    if (!deleteTarget) return;
    const { id, label } = deleteTarget;
    setDeleteTarget(null);
    try {
      await ipc.deleteTcpPort(id, activeProfileName);
      toast.success(`Released ${label}`);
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
        title="TCP Ports"
        description="Reserve persistent edge TCP ports for PostgreSQL, Redis, MySQL, SSH, and any raw binary protocol."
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
            {onStartTcpTunnel && (
              <Button size="sm" onClick={() => onStartTcpTunnel(selectedPreset)}>
                <PlugsConnectedIcon className="size-3.5" />
                Start TCP Tunnel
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
                Allocated TCP Ports
              </p>
              <p className="font-mono text-2xl font-semibold tracking-tight tabular-nums">
                {tcpPorts.length}
              </p>
              <p className="text-[11px] text-muted-foreground">
                Dedicated persistent edge ports
              </p>
            </div>
            <div className="flex size-10 items-center justify-center rounded-xl bg-brand-accent/15 text-foreground">
              <HardDrivesIcon size={20} weight="duotone" />
            </div>
          </CardContent>
        </Card>

        <Card className="border-border/60 bg-card/80 shadow-none">
          <CardContent className="flex items-center justify-between p-4">
            <div className="space-y-1">
              <p className="text-[11px] font-medium text-muted-foreground">
                Edge Regions
              </p>
              <p className="font-mono text-2xl font-semibold tracking-tight tabular-nums">
                {activeRegions || (tcpPorts.length > 0 ? 1 : 0)}
              </p>
              <p className="text-[11px] text-muted-foreground">
                Raw L4 TCP passthrough
              </p>
            </div>
            <div className="flex size-10 items-center justify-center rounded-xl bg-sky-500/15 text-sky-500">
              <DatabaseIcon size={20} weight="duotone" />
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
              <TerminalWindowIcon size={20} weight="duotone" />
            </div>
          </CardContent>
        </Card>
      </div>

      {/* Allocate New Port Card */}
      <Card className="overflow-hidden border-border/60 bg-card/80 shadow-none">
        <CardContent className="p-0">
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void handleAllocate();
            }}
            className="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between"
          >
            <div className="space-y-0.5">
              <h2 className="text-[13.5px] font-semibold tracking-tight text-foreground">
                Reserve Dedicated Port
              </h2>
              <p className="text-xs text-muted-foreground">
                Enter a specific port number or leave blank to auto-assign an available edge port.
              </p>
            </div>

            <div className="flex shrink-0 items-center gap-2">
              <div className="w-40">
                <NumberInput
                  aria-label="Requested Remote Port"
                  value={requestedPort}
                  onChange={setRequestedPort}
                  placeholder="Auto-assign"
                />
              </div>
              <Button type="submit" disabled={allocating} className="shrink-0">
                <PlusIcon className="size-4" />
                {allocating ? "Allocating…" : "Allocate Port"}
              </Button>
            </div>
          </form>

          <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border/50 bg-background/40 px-4 py-2.5">
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="mr-1 text-[11px] font-medium text-muted-foreground">
                Target preset:
              </span>
              {TCP_PRESETS.map((preset) => {
                const active = selectedPreset === preset.localPort;
                return (
                  <button
                    key={preset.label}
                    type="button"
                    onClick={() => setSelectedPreset(preset.localPort)}
                    className={
                      active
                        ? "inline-flex items-center gap-1 rounded-full border border-brand-accent/60 bg-brand-accent/15 px-2.5 py-0.5 text-[11px] font-medium whitespace-nowrap text-foreground transition-colors"
                        : "inline-flex items-center gap-1 rounded-full border border-border/60 bg-card/60 px-2.5 py-0.5 text-[11px] font-medium whitespace-nowrap text-muted-foreground transition-colors hover:border-border hover:text-foreground"
                    }
                  >
                    <span>{preset.label}</span>
                    <span className="font-mono text-[10px] opacity-70">:{preset.hint}</span>
                  </button>
                );
              })}
            </div>

            <button
              type="button"
              onClick={() =>
                copyText(
                  `telpora tcp ${selectedPreset}${typeof requestedPort === "number" ? ` --port ${requestedPort}` : ""}`,
                  "CLI command",
                )
              }
              title="Copy CLI command"
              className="inline-flex max-w-full items-center gap-1.5 rounded-lg border border-border/60 bg-card/70 px-2.5 py-1 font-mono text-[11px] text-muted-foreground transition-colors hover:border-border hover:text-foreground"
            >
              <span className="truncate">
                telpora tcp {selectedPreset}
                {typeof requestedPort === "number" ? ` --port ${requestedPort}` : ""}
              </span>
              <CopyIcon className="size-3 shrink-0" />
            </button>
          </div>
        </CardContent>
      </Card>

      {/* Filter Bar + Allocations List */}
      <div className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-sm font-semibold tracking-tight text-foreground">
            Allocated Ports{" "}
            <span className="font-mono text-xs font-normal text-muted-foreground tabular-nums">
              ({filteredPorts.length})
            </span>
          </h2>
          {tcpPorts.length > 0 && (
            <div className="relative w-full sm:w-60">
              <MagnifyingGlassIcon className="pointer-events-none absolute top-1/2 left-3 size-3.5 -translate-y-1/2 text-muted-foreground" />
              <input
                type="text"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="Filter ports or region…"
                className="h-8 w-full rounded-full border border-border/70 bg-card pr-3 pl-8 text-xs text-foreground placeholder:text-muted-foreground focus:border-ring focus:outline-none"
              />
            </div>
          )}
        </div>

        {filteredPorts.length === 0 ? (
          <EmptyState
            icon={<HardDrivesIcon className="size-6" />}
            title={
              tcpPorts.length === 0
                ? "No TCP ports allocated yet"
                : "No matching TCP ports"
            }
            description={
              tcpPorts.length === 0
                ? "Allocate a dedicated TCP port to expose local databases, SSH, or game servers on a stable remote port."
                : `No allocated ports matched "${search}".`
            }
            action={
              tcpPorts.length === 0 ? (
                <Button size="sm" disabled={allocating} onClick={() => void handleAllocate()}>
                  <PlusIcon className="size-4" />
                  Allocate Auto Port
                </Button>
              ) : undefined
            }
          />
        ) : (
          <div className="divide-y divide-border/60 overflow-hidden rounded-2xl border border-border/60 bg-card">
            {filteredPorts.map((p, idx) => {
              const port = getPortNumber(p);
              const endpoint = getPortEndpoint(p);
              const id = String(p.id ?? port ?? idx);
              const region = p.region ? String(p.region) : null;
              const cliCmd = `telpora tcp ${selectedPreset} --port ${port}`;

              return (
                <div
                  key={id}
                  className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5 transition-colors hover:bg-foreground/[0.02]"
                >
                  <div className="flex min-w-0 items-center gap-3">
                    <div className="flex size-9 shrink-0 items-center justify-center rounded-xl bg-sky-500/15 text-sky-500">
                      <HardDrivesIcon size={17} weight="duotone" />
                    </div>
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="truncate font-mono text-[13px] font-semibold text-foreground tabular-nums">
                          {endpoint}
                        </span>
                        <StatusBadge status="active" label="Allocated" />
                        {region && <Badge variant="outline">{region}</Badge>}
                      </div>
                      <p className="mt-0.5 truncate font-mono text-[11px] text-muted-foreground">
                        {cliCmd}
                      </p>
                    </div>
                  </div>

                  <div className="flex items-center gap-1.5">
                    <Button
                      size="xs"
                      variant="outline"
                      onClick={() => copyText(endpoint, "TCP endpoint")}
                    >
                      <CopyIcon className="size-3.5" />
                      Copy
                    </Button>
                    <Button
                      size="xs"
                      variant="ghost"
                      onClick={() => copyText(cliCmd, "CLI command")}
                    >
                      Copy CLI
                    </Button>
                    {onStartTcpTunnel && (
                      <Button
                        size="xs"
                        variant="secondary"
                        onClick={() => onStartTcpTunnel(selectedPreset)}
                      >
                        <PlugsConnectedIcon className="size-3.5" />
                        Connect
                      </Button>
                    )}
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      title="Release TCP port"
                      onClick={() => setDeleteTarget({ id, label: endpoint })}
                    >
                      <TrashIcon className="size-3.5 text-destructive" />
                    </Button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
        title="Release TCP port allocation?"
        description={
          deleteTarget
            ? `${deleteTarget.label} will be released immediately and active connections using this port will drop.`
            : ""
        }
        confirmLabel="Release Port"
        variant="destructive"
        onConfirm={() => void handleConfirmRelease()}
      />
    </div>
  );
}
