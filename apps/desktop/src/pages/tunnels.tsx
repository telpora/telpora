import { useEffect, useMemo, useState } from "react";
import {
  ArrowSquareOutIcon,
  MagnifyingGlassIcon,
  PlugsConnectedIcon,
  PlusIcon,
  QrCodeIcon,
  StopCircleIcon,
  WaveformIcon,
} from "@phosphor-icons/react";
import type { CapturedExchange, ManagedTunnel } from "@telpora/shared";
import { Button, CopyButton, EmptyState, cn } from "@telpora/ui";
import { openExternalUrl } from "../lib/ipc";

export interface TunnelsPageProps {
  tunnels: ManagedTunnel[];
  entries: CapturedExchange[];
  selectedTunnelId?: string | null;
  onSelectTunnel: (id: string | null) => void;
  onNewTunnel: () => void;
  onStopTunnel: (id: string) => Promise<void>;
  onStopAll: () => Promise<void>;
  onInspectTunnel: (scopeKey: string, entryId?: string | null) => void;
  onShowQr: (url: string, label: string) => void;
}

type DetailTab = "traffic" | "routing" | "overview";

export function TunnelsPage({
  tunnels,
  entries,
  selectedTunnelId,
  onSelectTunnel,
  onNewTunnel,
  onStopTunnel,
  onStopAll,
  onInspectTunnel,
  onShowQr,
}: TunnelsPageProps) {
  const [query, setQuery] = useState("");
  const [tab, setTab] = useState<DetailTab>("traffic");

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
    return entries
      .filter((e) => e.scope_key === active.scope_key)
      .slice(0, 60);
  }, [entries, active]);

  if (tunnels.length === 0) {
    return (
      <div className="telpora-view-enter flex flex-1 items-center justify-center p-8">
        <EmptyState
          icon={<PlugsConnectedIcon size={24} weight="duotone" />}
          title="No active tunnels"
          description="Expose a local HTTP service, static folder, or TCP port to get a live public URL."
          action={
            <Button size="sm" onClick={onNewTunnel}>
              <PlusIcon size={14} className="mr-1.5" />
              New Tunnel
            </Button>
          }
        />
      </div>
    );
  }

  const primaryUrl = active?.public_urls[0] ?? "";

  return (
    <div className="telpora-view-enter flex min-h-0 flex-1 overflow-hidden">
      {/* Left Master List */}
      <aside className="flex w-[276px] shrink-0 flex-col border-r border-border/50 bg-background">
        <div className="flex items-center gap-1.5 border-b border-border/50 p-2.5">
          <div className="relative flex-1">
            <MagnifyingGlassIcon
              size={13}
              className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-muted-foreground"
            />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Filter tunnels…"
              className="h-8 w-full rounded-lg border border-border/60 bg-muted/30 pr-2.5 pl-8 text-xs text-foreground placeholder:text-muted-foreground/60 focus:border-foreground/25 focus:outline-none"
            />
          </div>
          <Button size="sm" variant="outline" className="h-8 px-2.5" onClick={onNewTunnel}>
            <PlusIcon size={14} />
          </Button>
        </div>

        <div className="flex-1 overflow-y-auto p-1.5">
          <div className="space-y-0.5">
            {filtered.map((tunnel) => {
              const selected = active?.id === tunnel.id;
              const isLive = tunnel.status === "connected";
              return (
                <button
                  key={tunnel.id}
                  type="button"
                  onClick={() => onSelectTunnel(tunnel.id)}
                  className={cn(
                    "flex w-full items-start gap-2.5 rounded-lg px-2.5 py-2 text-left transition-colors",
                    selected
                      ? "bg-foreground/[0.08] text-foreground"
                      : "text-muted-foreground hover:bg-foreground/[0.04] hover:text-foreground",
                  )}
                >
                  <span
                    className={cn(
                      "mt-1.5 size-2 shrink-0 rounded-full",
                      isLive
                        ? "bg-success"
                        : tunnel.status === "reconnecting"
                          ? "bg-warning"
                          : "bg-muted-foreground/40",
                    )}
                  />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center justify-between gap-1.5">
                      <span className="truncate text-[13px] font-medium text-foreground">
                        {tunnel.name}
                      </span>
                      <span className="shrink-0 font-mono text-[10px] text-muted-foreground uppercase">
                        {tunnel.kind}
                      </span>
                    </div>
                    <div className="mt-0.5 truncate font-mono text-[11px] text-muted-foreground">
                      {tunnel.local_target}
                    </div>
                  </div>
                </button>
              );
            })}
          </div>
        </div>

        {tunnels.length > 1 ? (
          <div className="border-t border-border/50 p-2">
            <Button
              variant="ghost"
              size="sm"
              className="w-full justify-center text-xs text-muted-foreground hover:text-destructive"
              onClick={() => void onStopAll()}
            >
              Stop all ({tunnels.length})
            </Button>
          </div>
        ) : null}
      </aside>

      {/* Right Detail Pane */}
      {active ? (
        <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
          {/* Sticky Detail Header */}
          <div className="flex shrink-0 items-center justify-between gap-4 border-b border-border/50 px-5 py-3.5">
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <span
                  className={cn(
                    "size-2 shrink-0 rounded-full",
                    active.status === "connected"
                      ? "bg-success"
                      : active.status === "reconnecting"
                        ? "bg-warning"
                        : "bg-muted-foreground/40",
                  )}
                />
                <h2 className="truncate text-[15px] font-semibold tracking-tight text-foreground">
                  {active.name}
                </h2>
                <span className="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground uppercase">
                  {active.kind}
                </span>
                {active.origin === "mcp" ? (
                  <span className="rounded bg-brand-accent-soft px-1.5 py-0.5 font-mono text-[10px] font-medium text-foreground">
                    MCP
                  </span>
                ) : null}
              </div>
              {primaryUrl ? (
                <div className="mt-1 flex items-center gap-1.5 font-mono text-xs text-muted-foreground">
                  <span className="selectable truncate text-foreground/85">{primaryUrl}</span>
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
                  <ArrowSquareOutIcon size={14} className="mr-1.5" />
                  Open
                </Button>
              ) : null}
              {primaryUrl ? (
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => onShowQr(primaryUrl, active.name)}
                >
                  <QrCodeIcon size={14} />
                </Button>
              ) : null}
              <Button
                size="sm"
                variant="outline"
                className="text-destructive hover:bg-destructive/10 hover:text-destructive"
                onClick={() => void onStopTunnel(active.id)}
              >
                <StopCircleIcon size={14} className="mr-1.5" />
                Stop
              </Button>
            </div>
          </div>

          {/* Segmented Detail Tabs */}
          <div className="flex shrink-0 items-center justify-between border-b border-border/50 px-5 py-2">
            <div className="flex items-center gap-1">
              {(
                [
                  { id: "traffic", label: "Live Traffic" },
                  { id: "routing", label: "Routing" },
                  { id: "overview", label: "Details" },
                ] as const
              ).map((item) => (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setTab(item.id)}
                  className={cn(
                    "rounded-md px-2.5 py-1 text-xs font-medium transition-colors",
                    tab === item.id
                      ? "bg-foreground/[0.08] text-foreground"
                      : "text-muted-foreground hover:text-foreground",
                  )}
                >
                  {item.label}
                </button>
              ))}
            </div>
            {active.kind !== "tcp" ? (
              <button
                type="button"
                onClick={() => onInspectTunnel(active.scope_key)}
                className="inline-flex items-center gap-1 text-xs text-muted-foreground transition-colors hover:text-foreground"
              >
                <WaveformIcon size={13} />
                <span>Open in Traffic</span>
              </button>
            ) : null}
          </div>

          {/* Tab Body */}
          <div className="min-h-0 flex-1 overflow-y-auto p-5">
            {tab === "traffic" ? (
              active.kind === "tcp" ? (
                <div className="rounded-xl border border-dashed border-border/60 p-8 text-center text-xs text-muted-foreground">
                  Raw TCP streams are forwarded directly without HTTP inspection.
                </div>
              ) : tunnelEntries.length === 0 ? (
                <div className="rounded-xl border border-dashed border-border/60 p-8 text-center text-xs text-muted-foreground">
                  Waiting for requests to <span className="font-mono text-foreground">{primaryUrl}</span>…
                </div>
              ) : (
                <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                  {tunnelEntries.map((entry) => (
                    <button
                      key={entry.id}
                      type="button"
                      onClick={() => onInspectTunnel(active.scope_key, entry.id)}
                      className="flex w-full items-center justify-between gap-3 px-3.5 py-2 text-left text-xs transition-colors hover:bg-foreground/[0.03]"
                    >
                      <div className="flex min-w-0 items-center gap-2.5">
                        <span
                          className={cn(
                            "w-9 shrink-0 font-mono text-[11px] font-semibold tabular-nums",
                            (entry.status ?? 0) >= 500
                              ? "text-destructive"
                              : (entry.status ?? 0) >= 400
                                ? "text-warning"
                                : "text-success",
                          )}
                        >
                          {entry.status ?? "···"}
                        </span>
                        <span className="w-12 shrink-0 font-mono text-[11px] font-medium text-muted-foreground">
                          {entry.method}
                        </span>
                        <span className="truncate font-mono text-foreground">{entry.path}</span>
                      </div>
                      <span className="shrink-0 font-mono text-[11px] text-muted-foreground tabular-nums">
                        {entry.duration_ms}ms
                      </span>
                    </button>
                  ))}
                </div>
              )
            ) : tab === "routing" ? (
              <div className="space-y-4">
                <DetailRow label="Local Target" value={active.local_target} mono />
                <DetailRow
                  label="Public URLs"
                  value={active.public_urls.join(", ") || "—"}
                  mono
                />
                {active.path_routes.length > 0 ? (
                  <div className="space-y-1.5">
                    <div className="text-xs font-medium text-muted-foreground">Path Routes</div>
                    <div className="space-y-1">
                      {active.path_routes.map((r) => (
                        <div
                          key={r}
                          className="rounded-lg border border-border/50 bg-muted/30 px-3 py-1.5 font-mono text-xs"
                        >
                          {r}
                        </div>
                      ))}
                    </div>
                  </div>
                ) : null}
              </div>
            ) : (
              <div className="space-y-3">
                <DetailRow label="Connection" value={active.profile} />
                <DetailRow label="Protocol" value={active.kind.toUpperCase()} mono />
                {active.region ? <DetailRow label="Region" value={active.region} mono /> : null}
                <DetailRow label="Status" value={active.status} />
                <DetailRow
                  label="Started"
                  value={new Date(active.started_at_unix_ms).toLocaleTimeString()}
                />
                {active.expires_at_unix_ms ? (
                  <DetailRow
                    label="Auto-Closes"
                    value={new Date(active.expires_at_unix_ms).toLocaleTimeString()}
                  />
                ) : null}
                {active.last_error ? (
                  <DetailRow label="Last Error" value={active.last_error} />
                ) : null}
              </div>
            )}
          </div>
        </div>
      ) : null}
    </div>
  );
}

function DetailRow({
  label,
  value,
  mono,
}: {
  label: string;
  value: string;
  mono?: boolean;
}) {
  return (
    <div className="flex items-center justify-between gap-4 border-b border-border/40 py-2 text-xs">
      <span className="text-muted-foreground">{label}</span>
      <span className={cn("selectable truncate text-foreground", mono && "font-mono")}>
        {value}
      </span>
    </div>
  );
}
