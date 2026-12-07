import { useCallback, useEffect, useState } from "react";
import {
  ArrowSquareOutIcon,
  ArrowsClockwiseIcon,
  FolderSimplePlusIcon,
  LightningIcon,
  PlusIcon,
  PowerIcon,
  QrCodeIcon,
  RobotIcon,
  SquaresFourIcon,
  StopIcon,
  TerminalWindowIcon,
  XIcon,
} from "@phosphor-icons/react";
import type {
  CliInstallStatus,
  DaemonHealth,
  DiscoveredService,
  ManagedTunnel,
} from "@telpora/shared";
import {
  Badge,
  Button,
  CopyButton,
  TelporaMark,
  TextInput,
  Toaster,
  toast,
} from "@telpora/ui";
import { formatCountdown } from "./lib/format";
import { ipc, isTauriRuntime, listenEvent, openExternalUrl, pickFolderDialog } from "./lib/ipc";

export function TrayApp() {
  const [health, setHealth] = useState<DaemonHealth | null>(null);
  const [tunnels, setTunnels] = useState<ManagedTunnel[]>([]);
  const [services, setServices] = useState<DiscoveredService[]>([]);
  const [cliStatus, setCliStatus] = useState<CliInstallStatus | null>(null);
  const [quickTarget, setQuickTarget] = useState("");
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [draggingFolder, setDraggingFolder] = useState(false);
  const [qrView, setQrView] = useState<{ url: string; svg: string } | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());

  const hydrate = useCallback(async () => {
    try {
      const [h, t, s, c] = await Promise.all([
        ipc.getDaemonHealth().catch(() => null),
        ipc.listTunnels().catch(() => []),
        ipc.discoverLocalServices().catch(() => []),
        ipc.getCliInstallStatus().catch(() => null),
      ]);
      setHealth(h);
      setTunnels(t);
      setServices(s.slice(0, 5));
      setCliStatus(c);
    } catch {
      // ignore offline preview
    }
  }, []);

  const handleShareFolder = useCallback(async (folderPath: string) => {
    setBusyKey("folder");
    try {
      const started = await ipc.startStaticFolderTunnel({
        folder_path: folderPath,
        spa: true,
      });
      toast.success(`Shared folder → ${started.public_urls[0] ?? started.name}`);
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setBusyKey(null);
    }
  }, []);

  useEffect(() => {
    void hydrate();
    const unsubs: Array<() => void> = [];

    void listenEvent<ManagedTunnel[]>("tunnels://updated", (list) => {
      setTunnels(list);
    }).then((fn) => unsubs.push(fn));

    void listenEvent<unknown>("tray://opened", () => {
      void hydrate();
    }).then((fn) => unsubs.push(fn));

    if (isTauriRuntime()) {
      void import("@tauri-apps/api/webview")
        .then(({ getCurrentWebview }) =>
          getCurrentWebview().onDragDropEvent((event) => {
            if (event.payload.type === "over" || event.payload.type === "enter") {
              setDraggingFolder(true);
            } else if (event.payload.type === "leave") {
              setDraggingFolder(false);
            } else if (event.payload.type === "drop") {
              setDraggingFolder(false);
              const first = event.payload.paths?.[0];
              if (first) {
                void handleShareFolder(first);
              }
            }
          }),
        )
        .then((unlisten) => unsubs.push(unlisten))
        .catch(() => {});
    }

    const tick = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => {
      for (const u of unsubs) u();
      window.clearInterval(tick);
    };
  }, [hydrate, handleShareFolder]);

  const handleQuickShare = async (target: string, key = "quick") => {
    const trimmed = target.trim();
    if (!trimmed) return;
    setBusyKey(key);
    try {
      const started = await ipc.startHttpTunnel({ target: trimmed });
      if (key === "quick") {
        setQuickTarget("");
      }
      toast.success(`Exposed ${started.public_urls[0] ?? started.name}`);
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setBusyKey(null);
    }
  };

  const handleBrowseFolder = async () => {
    const folder = await pickFolderDialog("Choose folder to share");
    if (folder) {
      await handleShareFolder(folder);
    }
  };

  const handleShowQr = async (url: string) => {
    try {
      const svg = await ipc.renderTunnelQr(url);
      setQrView({ url, svg });
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleInstallCli = async () => {
    setBusyKey("cli");
    try {
      const next = await ipc.installCliToPath();
      setCliStatus(next);
      toast.success("Installed `telpora` CLI in PATH");
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setBusyKey(null);
    }
  };

  const showCliBanner =
    cliStatus?.state === "not_installed" || cliStatus?.state === "outdated";

  return (
    <div className="relative flex h-screen flex-col overflow-hidden rounded-2xl border border-border/60 bg-background text-foreground">
      <Toaster position="bottom-center" />

      {/* Drag-and-Drop Static Folder Overlay */}
      {draggingFolder && (
        <div className="absolute inset-0 z-30 flex flex-col items-center justify-center gap-2 rounded-2xl border-2 border-dashed border-brand-accent bg-background/95 p-6 text-center">
          <FolderSimplePlusIcon size={32} weight="duotone" className="text-brand-accent" />
          <p className="text-sm font-semibold text-foreground">Drop folder to share instantly</p>
          <p className="text-xs text-muted-foreground">
            Served locally with SPA fallback over HTTPS
          </p>
        </div>
      )}

      {/* Inline QR Overlay */}
      {qrView && (
        <div className="absolute inset-0 z-30 flex flex-col items-center justify-center gap-3 rounded-2xl bg-background/98 p-5">
          <button
            type="button"
            aria-label="Close QR"
            onClick={() => setQrView(null)}
            className="absolute top-3 right-3 rounded-full p-1.5 text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground"
          >
            <XIcon className="size-4" />
          </button>
          <div
            className="overflow-hidden rounded-2xl border border-border bg-white p-3"
            dangerouslySetInnerHTML={{ __html: qrView.svg }}
          />
          <p className="max-w-full truncate font-mono text-xs text-muted-foreground">
            {qrView.url}
          </p>
          <CopyButton value={qrView.url} />
        </div>
      )}

      {/* Tray Header */}
      <header className="flex items-center justify-between px-4 py-3">
        <div className="flex items-center gap-2.5">
          <TelporaMark className="h-5 w-9" />
          <span className="text-sm font-semibold tracking-tight">Telpora</span>
          <span className="inline-flex items-center gap-1.5 rounded-md bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground tabular-nums">
            <span
              className={`size-1.5 rounded-full ${health?.ok ? "bg-emerald-500" : "bg-muted-foreground/50"}`}
            />
            {health?.ok ? `PID ${health.pid}` : "Offline"}
          </span>
        </div>
        <div className="flex items-center gap-1">
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={() => void hydrate()}
            title="Refresh"
          >
            <ArrowsClockwiseIcon className="size-3.5" />
          </Button>
          <Button variant="default" size="xs" onClick={() => void ipc.openMainWindow()}>
            <SquaresFourIcon className="size-3" />
            Workbench
          </Button>
        </div>
      </header>

      {/* Body */}
      <div className="flex-1 space-y-3 overflow-y-auto px-3.5 pb-3">
        {/* CLI PATH Install Prompt */}
        {showCliBanner && (
          <div className="flex items-center justify-between gap-2 rounded-2xl bg-card px-3.5 py-2.5 text-xs">
            <div className="flex items-center gap-2 font-medium">
              <TerminalWindowIcon className="size-3.5 text-brand-accent" />
              <span>
                {cliStatus.state === "outdated" ? "CLI link outdated" : "Install `telpora` CLI"}
              </span>
            </div>
            <Button
              size="xs"
              variant="secondary"
              disabled={busyKey !== null}
              onClick={() => void handleInstallCli()}
            >
              {busyKey === "cli" ? "…" : "Install"}
            </Button>
          </div>
        )}

        {/* Quick Share Input */}
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void handleQuickShare(quickTarget, "quick");
          }}
          className="flex items-center gap-1.5"
        >
          <div className="min-w-0 flex-1">
            <TextInput
              value={quickTarget}
              onChange={setQuickTarget}
              placeholder="Port or URL (e.g. 3000)"
              className="h-8 text-xs"
              disabled={busyKey !== null}
            />
          </div>
          <Button
            type="submit"
            size="sm"
            variant="secondary"
            className="h-8 shrink-0"
            disabled={busyKey !== null || !quickTarget.trim()}
          >
            <LightningIcon className="size-3.5" />
            {busyKey === "quick" ? "…" : "Expose"}
          </Button>
        </form>

        {/* Active Tunnels */}
        <section className="space-y-1.5">
          <div className="flex items-center justify-between px-1">
            <span className="text-[10.5px] font-semibold tracking-widest text-muted-foreground/70 uppercase">
              Active Tunnels ({tunnels.length})
            </span>
            {tunnels.length > 0 ? (
              <button
                type="button"
                onClick={() => void ipc.stopAllTunnels()}
                className="cursor-pointer text-[11px] font-medium text-destructive hover:opacity-80"
              >
                Stop all
              </button>
            ) : (
              <button
                type="button"
                onClick={() => void ipc.openMainWindow()}
                className="flex cursor-pointer items-center gap-0.5 text-[11px] font-medium text-emerald-500 hover:opacity-80"
              >
                <PlusIcon className="size-3" /> New
              </button>
            )}
          </div>

          {tunnels.length === 0 ? (
            <div className="rounded-2xl bg-card px-4 py-5 text-center text-xs text-muted-foreground">
              No active tunnels. Expose a port above or a local service below.
            </div>
          ) : (
            <div className="space-y-1.5">
              {tunnels.map((t) => {
                const url = t.public_urls[0] ?? "";
                const ttl = formatCountdown(t.expires_at_unix_ms, nowMs);
                return (
                  <div
                    key={t.id}
                    className="rounded-2xl bg-card px-3.5 py-2.5 transition-colors hover:bg-card/80"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <span className="truncate text-xs font-semibold">{t.name}</span>
                        <Badge variant="outline" className="font-mono text-[9px] uppercase">
                          {t.profile}
                        </Badge>
                        {t.origin === "mcp" && (
                          <Badge variant="secondary" className="gap-1 text-[9px]">
                            <RobotIcon className="size-2.5" />
                            MCP{ttl ? ` ${ttl}` : ""}
                          </Badge>
                        )}
                      </div>
                      <div className="flex items-center gap-0.5">
                        {url && (
                          <>
                            <CopyButton value={url} />
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              title="QR Code"
                              onClick={() => void handleShowQr(url)}
                            >
                              <QrCodeIcon className="size-3.5" />
                            </Button>
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              title="Open URL"
                              onClick={() => void openExternalUrl(url)}
                            >
                              <ArrowSquareOutIcon className="size-3.5" />
                            </Button>
                          </>
                        )}
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          className="text-destructive hover:bg-destructive/10"
                          title="Stop tunnel"
                          onClick={() => void ipc.stopTunnel(t.id)}
                        >
                          <StopIcon className="size-3" />
                        </Button>
                      </div>
                    </div>
                    <p className="mt-1 truncate font-mono text-[11px] text-muted-foreground">
                      {url || t.local_target}
                    </p>
                  </div>
                );
              })}
            </div>
          )}
        </section>

        {/* Detected Local Services */}
        <section className="space-y-1.5">
          <span className="px-1 text-[10.5px] font-semibold tracking-widest text-muted-foreground/70 uppercase">
            Local Services
          </span>
          {services.length === 0 ? (
            <p className="px-1 text-[11px] text-muted-foreground">
              No listening dev servers detected yet.
            </p>
          ) : (
            <div className="divide-y divide-border/50 overflow-hidden rounded-2xl bg-card">
              {services.map((svc) => (
                <div
                  key={svc.id}
                  className="flex items-center justify-between gap-2 px-3.5 py-2.5"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <LightningIcon className="size-3 shrink-0 text-muted-foreground" />
                      <span className="truncate text-xs font-medium">{svc.name}</span>
                    </div>
                    <p className="truncate font-mono text-[10px] text-muted-foreground">
                      {svc.target_url}
                      {svc.port ? ` · :${svc.port}` : ""}
                    </p>
                  </div>
                  <Button
                    variant="secondary"
                    size="xs"
                    disabled={busyKey !== null}
                    onClick={() => void handleQuickShare(svc.target_url, svc.id)}
                  >
                    {busyKey === svc.id ? "…" : "Expose"}
                  </Button>
                </div>
              ))}
            </div>
          )}
        </section>

        {/* Static Folder Picker */}
        <button
          type="button"
          disabled={busyKey !== null}
          onClick={() => void handleBrowseFolder()}
          className={`flex w-full cursor-pointer items-center justify-center gap-2 rounded-2xl px-3.5 py-3 text-xs transition-colors disabled:opacity-60 ${
            draggingFolder
              ? "bg-emerald-500/15 text-foreground ring-1 ring-emerald-500"
              : "bg-card text-muted-foreground hover:text-foreground"
          }`}
        >
          <FolderSimplePlusIcon className="size-4 text-emerald-500" />
          <span>
            {busyKey === "folder"
              ? "Publishing static folder…"
              : draggingFolder
                ? "Release to publish folder live"
                : "Share a static folder…"}
          </span>
        </button>
      </div>

      {/* Footer Strip */}
      <footer className="flex items-center justify-between gap-2 border-t border-border/50 bg-card px-4 py-2.5">
        <Button
          size="xs"
          variant="ghost"
          onClick={() => void ipc.quitUiKeepTunnels()}
          title="Close Desktop UI while keeping background tunnels alive"
        >
          Quit UI (Keep Tunnels)
        </Button>
        <Button size="xs" variant="destructive" onClick={() => void ipc.stopAllAndQuit()}>
          <PowerIcon className="size-3" />
          Stop All &amp; Quit
        </Button>
      </footer>
    </div>
  );
}
