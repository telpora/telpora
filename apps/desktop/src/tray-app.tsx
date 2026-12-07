import { useCallback, useEffect, useState } from "react";
import {
  ArrowSquareOutIcon,
  FolderSimplePlusIcon,
  LightningIcon,
  PowerIcon,
  QrCodeIcon,
  RobotIcon,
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
  StatusBadge,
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
  const [busy, setBusy] = useState(false);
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
    setBusy(true);
    try {
      const started = await ipc.startStaticFolderTunnel({
        folder_path: folderPath,
        spa: true,
      });
      toast.success(`Shared folder → ${started.public_urls[0] ?? started.name}`);
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setBusy(false);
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

  const handleQuickShare = async (target: string) => {
    const trimmed = target.trim();
    if (!trimmed) return;
    setBusy(true);
    try {
      const started = await ipc.startHttpTunnel({ target: trimmed });
      setQuickTarget("");
      toast.success(`Shared ${started.public_urls[0] ?? started.name}`);
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setBusy(false);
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
    setBusy(true);
    try {
      const next = await ipc.installCliToPath();
      setCliStatus(next);
      toast.success("Installed `telpora` CLI in PATH");
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setBusy(false);
    }
  };

  const showCliBanner =
    cliStatus?.state === "not_installed" || cliStatus?.state === "outdated";

  return (
    <div className="relative flex h-screen flex-col overflow-hidden rounded-2xl border border-border/70 bg-card/95 text-foreground shadow-2xl backdrop-blur-xl">
      <Toaster position="bottom-center" />

      {/* Drag-and-Drop Static Folder Overlay */}
      {draggingFolder && (
        <div className="absolute inset-0 z-30 flex flex-col items-center justify-center gap-2 rounded-2xl border-2 border-dashed border-brand-accent bg-background/90 p-6 text-center backdrop-blur-md">
          <FolderSimplePlusIcon size={32} weight="duotone" className="text-brand-accent" />
          <p className="text-sm font-semibold text-foreground">Drop folder to share instantly</p>
          <p className="text-xs text-muted-foreground">
            Served locally with SPA fallback over HTTPS
          </p>
        </div>
      )}

      {/* Inline QR Overlay */}
      {qrView && (
        <div className="absolute inset-0 z-30 flex flex-col items-center justify-center gap-3 bg-card/98 p-5 backdrop-blur-md">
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

      {/* Header */}
      <header className="flex items-center justify-between px-3.5 py-3">
        <div className="flex items-center gap-2">
          <TelporaMark className="h-4 w-7" />
          <span className="text-xs font-semibold tracking-tight">telpora</span>
          <StatusBadge
            status={health?.ok ? "active" : "inactive"}
            label={health?.ok ? `PID ${health.pid}` : "Offline"}
          />
        </div>
        <Button size="xs" variant="ghost" onClick={() => void ipc.openMainWindow()}>
          <ArrowSquareOutIcon className="size-3.5" />
          Workbench
        </Button>
      </header>

      <div className="mx-3 h-px bg-border/60" />

      {/* CLI PATH Install Prompt */}
      {showCliBanner && (
        <div className="mx-3 mt-2.5 flex items-center justify-between gap-2 rounded-xl bg-brand-accent-soft px-3 py-2 text-xs">
          <div className="flex items-center gap-1.5 font-medium">
            <TerminalWindowIcon className="size-3.5" />
            <span>
              {cliStatus.state === "outdated" ? "CLI link outdated" : "Install `telpora` CLI"}
            </span>
          </div>
          <Button size="xs" disabled={busy} onClick={() => void handleInstallCli()}>
            Install
          </Button>
        </div>
      )}

      {/* Quick Share Bar + Native Folder Picker */}
      <div className="space-y-2 p-3">
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void handleQuickShare(quickTarget);
          }}
          className="flex items-center gap-1.5"
        >
          <div className="min-w-0 flex-1">
            <TextInput
              value={quickTarget}
              onChange={setQuickTarget}
              placeholder="Port or URL (3000, app.test)"
              disabled={busy}
            />
          </div>
          <Button
            type="button"
            size="icon-sm"
            variant="outline"
            disabled={busy}
            title="Share a static folder (or drag & drop here)"
            onClick={() => void handleBrowseFolder()}
          >
            <FolderSimplePlusIcon className="size-4" />
          </Button>
          <Button type="submit" size="sm" disabled={busy || !quickTarget.trim()}>
            <LightningIcon className="size-3.5" />
            Share
          </Button>
        </form>

        {services.length > 0 && (
          <div className="flex flex-wrap gap-1">
            {services.map((svc) => (
              <button
                key={svc.id}
                type="button"
                disabled={busy}
                onClick={() => void handleQuickShare(svc.target_url)}
                className="inline-flex items-center gap-1 rounded-lg bg-foreground/[0.04] px-2 py-0.5 font-mono text-[10.5px] text-muted-foreground transition-colors hover:bg-foreground/[0.08] hover:text-foreground"
              >
                <span>{svc.name}</span>
                {svc.port ? <span className="opacity-60">:{svc.port}</span> : null}
              </button>
            ))}
          </div>
        )}
      </div>

      {/* Live Active Tunnels */}
      <div className="min-h-0 flex-1 overflow-y-auto px-3 pb-3">
        <div className="mb-2 flex items-center justify-between text-[11px] font-medium text-muted-foreground">
          <span>Active Tunnels ({tunnels.length})</span>
          {tunnels.length > 0 && (
            <button
              type="button"
              onClick={() => void ipc.stopAllTunnels()}
              className="text-[11px] text-destructive hover:underline"
            >
              Stop all
            </button>
          )}
        </div>

        {tunnels.length === 0 ? (
          <div className="flex flex-col items-center justify-center rounded-2xl border border-dashed border-border/70 py-10 text-center">
            <p className="text-xs font-medium text-foreground">No active tunnels</p>
            <p className="mt-1 max-w-[240px] text-[11px] text-muted-foreground">
              Drop any folder here, share a port above, or run `telpora share 3000`.
            </p>
          </div>
        ) : (
          <div className="space-y-2">
            {tunnels.map((t) => {
              const url = t.public_urls[0] ?? "";
              const ttl = formatCountdown(t.expires_at_unix_ms, nowMs);
              return (
                <div
                  key={t.id}
                  className="space-y-1.5 rounded-xl bg-background/70 p-2.5 transition-colors hover:bg-background"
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
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          title="QR Code"
                          onClick={() => void handleShowQr(url)}
                        >
                          <QrCodeIcon className="size-3.5" />
                        </Button>
                      )}
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        title="Stop tunnel"
                        onClick={() => void ipc.stopTunnel(t.id)}
                      >
                        <StopIcon className="size-3.5 text-destructive" />
                      </Button>
                    </div>
                  </div>
                  <div className="flex items-center justify-between gap-1.5 font-mono text-[11px] text-muted-foreground">
                    <button
                      type="button"
                      onClick={() => url && void openExternalUrl(url)}
                      className="truncate text-left text-foreground hover:underline"
                    >
                      {url || t.local_target}
                    </button>
                    {url && <CopyButton value={url} />}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Footer */}
      <footer className="flex items-center justify-between gap-2 border-t border-border/60 bg-background/50 px-3 py-2">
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
