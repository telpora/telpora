import { useCallback, useEffect, useRef, useState } from "react";
import {
  ArrowSquareOutIcon,
  CloudIcon,
  FolderOpenIcon,
  HardDrivesIcon,
  LightningIcon,
  PowerIcon,
  StopCircleIcon,
} from "@phosphor-icons/react";
import type {
  DiscoveredService,
  ManagedTunnel,
  ProfileRecord,
  ProfileSnapshot,
} from "@telpora/shared";
import { Button, CopyButton, TelporaMark, cn } from "@telpora/ui";
import { ipc, isTauriRuntime, listenEvent, openExternalUrl } from "./lib/ipc";
import { isLinux } from "./lib/platform";
import {
  applyDomTheme,
  getSavedThemePreference,
  subscribeThemeChanges,
  type ThemePreference,
} from "./lib/theme";

export function TrayApp() {
  const [hydrating, setHydrating] = useState(true);
  const [profiles, setProfiles] = useState<ProfileRecord[]>([]);
  const [snapshot, setSnapshot] = useState<ProfileSnapshot | null>(null);
  const [tunnels, setTunnels] = useState<ManagedTunnel[]>([]);
  const [services, setServices] = useState<DiscoveredService[]>([]);
  const [quickPort, setQuickPort] = useState("");
  const [starting, setStarting] = useState(false);
  const [draggingFolder, setDraggingFolder] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const themePrefRef = useRef<ThemePreference>(getSavedThemePreference());

  const hydrate = useCallback(async () => {
    try {
      await ipc.ensureDaemonRunning().catch(() => null);
      const [profs, snap, tuns, svcs] = await Promise.all([
        ipc.listProfiles().catch(() => []),
        ipc.getActiveProfile().catch(() => null),
        ipc.listTunnels().catch(() => []),
        ipc.discoverLocalServices().catch(() => []),
      ]);
      setProfiles(profs);
      setSnapshot(snap);
      setTunnels(tuns);
      setServices(svcs);
    } finally {
      setHydrating(false);
    }
  }, []);

  useEffect(() => {
    applyDomTheme(themePrefRef.current);
    const unsubTheme = subscribeThemeChanges(
      () => themePrefRef.current,
      (nextPref) => {
        themePrefRef.current = nextPref;
      },
    );

    void hydrate();

    const unsubs: Array<() => void> = [unsubTheme];
    void listenEvent<ManagedTunnel[]>("tunnels://updated", setTunnels).then((u) => unsubs.push(u));
    void listenEvent<string>("profiles://updated", () => {
      void hydrate();
    }).then((u) => unsubs.push(u));

    // Drag-and-drop static folder sharing onto Tray popover
    if (isTauriRuntime()) {
      void import("@tauri-apps/api/webviewWindow").then(async ({ getCurrentWebviewWindow }) => {
        const unlisten = await getCurrentWebviewWindow().onDragDropEvent((event) => {
          if (event.payload.type === "over") {
            setDraggingFolder(true);
          } else if (event.payload.type === "leave") {
            setDraggingFolder(false);
          } else if (event.payload.type === "drop") {
            setDraggingFolder(false);
            const firstPath = event.payload.paths?.[0];
            if (firstPath) {
              void ipc
                .startStaticFolderTunnel({ folder_path: firstPath, spa: true })
                .then(() => ipc.listTunnels().then(setTunnels))
                .catch((e) => setError(String(e)));
            }
          }
        });
        unsubs.push(unlisten);
      });
    }

    return () => {
      for (const u of unsubs) u();
    };
  }, [hydrate]);

  const isAuthenticated =
    profiles.length > 0 &&
    (snapshot?.auth_state === "authenticated" || snapshot?.auth_state === "offline");

  const activeLabel =
    snapshot?.profile.edition === "cloud"
      ? (snapshot.active_workspace?.name ?? "Telpora Cloud")
      : (snapshot?.profile.name ?? "Self-Hosted");

  const handleExpose = async (target: string, name?: string) => {
    const clean = target.trim();
    if (!clean) return;
    setError(null);
    setStarting(true);
    try {
      await ipc.startHttpTunnel({ target: clean, name: name ?? null });
      setQuickPort("");
      setTunnels(await ipc.listTunnels());
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setStarting(false);
    }
  };

  // Strict Unauthenticated Tray Gate: zero empty tunnel shell or dead controls
  if (!hydrating && !isAuthenticated) {
    return (
      <div
        className={cn(
          "flex h-dvh w-full flex-col justify-between overflow-hidden border border-border/60 bg-popover/92 p-5 text-popover-foreground select-none",
          !isLinux && "rounded-2xl",
        )}
      >
        <div className="flex flex-1 flex-col items-center justify-center text-center">
          <div className="mb-3.5 flex size-11 items-center justify-center rounded-2xl border border-border/60 bg-card shadow-xs">
            <TelporaMark className="size-5" />
          </div>
          <h1 className="text-[15px] font-semibold tracking-tight">Sign in to Telpora</h1>
          <p className="mt-1 max-w-[260px] text-xs leading-relaxed text-muted-foreground">
            Connect Telpora Cloud or a self-hosted server to start exposing local ports.
          </p>

          <div className="mt-5 w-full space-y-2">
            <button
              type="button"
              onClick={async () => {
                await ipc.hideTrayWindow();
                await ipc.openMainWindow();
                void ipc.loginWithBrowser(null, null).catch(() => {});
              }}
              className="flex h-9 w-full items-center justify-center gap-1.5 rounded-xl bg-brand-accent px-3 text-xs font-semibold text-brand-accent-foreground transition-all hover:brightness-95"
            >
              <CloudIcon size={15} weight="duotone" />
              <span>Continue with Telpora Cloud</span>
            </button>
            <Button
              variant="outline"
              size="sm"
              className="w-full justify-center rounded-xl"
              onClick={async () => {
                await ipc.hideTrayWindow();
                await ipc.openMainWindow();
              }}
            >
              <HardDrivesIcon size={14} className="mr-1.5" />
              Connect Self-Hosted Server
            </Button>
          </div>
        </div>

        <div className="flex items-center justify-end border-t border-border/50 pt-2.5">
          <button
            type="button"
            onClick={() => void ipc.quitUiKeepTunnels()}
            className="inline-flex items-center gap-1 text-[11.5px] text-muted-foreground transition-colors hover:text-foreground"
          >
            <PowerIcon size={13} />
            <span>Quit Telpora</span>
          </button>
        </div>
      </div>
    );
  }

  return (
    <div
      className={cn(
        "relative flex h-dvh w-full flex-col overflow-hidden border border-border/60 bg-popover/92 text-popover-foreground select-none",
        !isLinux && "rounded-2xl",
        draggingFolder && "ring-2 ring-brand-accent",
      )}
    >
      {/* Header */}
      <header className="flex shrink-0 items-center justify-between border-b border-border/50 px-3.5 py-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <TelporaMark className="size-4 shrink-0" />
          <span className="truncate text-[13px] font-semibold tracking-tight text-foreground">
            {activeLabel}
          </span>
          {snapshot?.auth_state === "offline" ? (
            <span className="rounded bg-warning/15 px-1.5 py-0.5 text-[10px] font-medium text-warning">
              Offline
            </span>
          ) : null}
        </div>
        <button
          type="button"
          onClick={async () => {
            await ipc.hideTrayWindow();
            await ipc.openMainWindow();
          }}
          className="inline-flex items-center gap-1 rounded-md px-2 py-1 text-[11.5px] font-medium text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
        >
          <span>Workbench</span>
          <ArrowSquareOutIcon size={12} />
        </button>
      </header>

      {/* Quick Expose */}
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void handleExpose(quickPort);
        }}
        className="flex shrink-0 items-center gap-1.5 border-b border-border/50 px-3.5 py-2.5"
      >
        <input
          type="text"
          value={quickPort}
          onChange={(e) => setQuickPort(e.target.value)}
          placeholder="Port or URL (e.g. 3000)"
          className="h-8 min-w-0 flex-1 rounded-lg border border-border/60 bg-background/70 px-2.5 font-mono text-xs text-foreground placeholder:text-muted-foreground/60 focus:border-foreground/25 focus:outline-none"
        />
        <button
          type="submit"
          disabled={starting || !quickPort.trim()}
          className="flex h-8 shrink-0 items-center gap-1 rounded-lg bg-brand-accent px-2.5 text-xs font-semibold text-brand-accent-foreground transition-all hover:brightness-95 disabled:opacity-45"
        >
          <LightningIcon size={12} weight="fill" />
          <span>Expose</span>
        </button>
      </form>

      {error ? (
        <div className="mx-3.5 mt-2 rounded-lg border border-destructive/30 bg-destructive/10 px-2.5 py-1.5 text-[11px] text-destructive">
          {error}
        </div>
      ) : null}

      {/* Scrollable Body */}
      <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-3.5 py-3">
        {/* Active Tunnels */}
        <section className="space-y-1.5">
          <div className="flex items-center justify-between text-[10.5px] font-semibold tracking-wider text-muted-foreground uppercase">
            <span>Active Tunnels</span>
            {tunnels.length > 0 ? (
              <span className="font-mono tabular-nums">{tunnels.length}</span>
            ) : null}
          </div>
          {tunnels.length === 0 ? (
            <div className="rounded-xl border border-dashed border-border/60 px-3 py-4 text-center text-[11.5px] text-muted-foreground">
              No active tunnels. Enter a port above or drop a folder here.
            </div>
          ) : (
            <div className="divide-y divide-border/40 overflow-hidden rounded-xl border border-border/50 bg-card/80">
              {tunnels.map((t) => {
                const url = t.public_urls[0] ?? "";
                return (
                  <div
                    key={t.id}
                    className="flex items-center justify-between gap-2 px-2.5 py-2"
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      <span
                        className={cn(
                          "size-2 shrink-0 rounded-full",
                          t.status === "connected" ? "bg-success" : "bg-warning",
                        )}
                      />
                      <div className="min-w-0">
                        <div className="truncate text-xs font-medium text-foreground">
                          {t.name}
                        </div>
                        <div className="truncate font-mono text-[10.5px] text-muted-foreground">
                          {url.replace(/^https?:\/\//, "") || t.local_target}
                        </div>
                      </div>
                    </div>
                    <div className="flex shrink-0 items-center gap-0.5">
                      {url ? <CopyButton value={url} size="icon-xs" /> : null}
                      {url.startsWith("http") ? (
                        <button
                          type="button"
                          title="Open"
                          onClick={() => void openExternalUrl(url)}
                          className="flex size-6 items-center justify-center rounded-md text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground"
                        >
                          <ArrowSquareOutIcon size={13} />
                        </button>
                      ) : null}
                      <button
                        type="button"
                        title="Stop"
                        onClick={async () => {
                          await ipc.stopTunnel(t.id);
                          setTunnels(await ipc.listTunnels());
                        }}
                        className="flex size-6 items-center justify-center rounded-md text-muted-foreground hover:bg-destructive/10 hover:text-destructive"
                      >
                        <StopCircleIcon size={14} />
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </section>

        {/* Detected Local Services */}
        {services.length > 0 ? (
          <section className="space-y-1.5">
            <div className="text-[10.5px] font-semibold tracking-wider text-muted-foreground uppercase">
              Local Services
            </div>
            <div className="divide-y divide-border/40 overflow-hidden rounded-xl border border-border/50 bg-card/80">
              {services.slice(0, 4).map((svc) => (
                <div
                  key={`${svc.source}-${svc.port}-${svc.name}`}
                  className="flex items-center justify-between gap-2 px-2.5 py-2"
                >
                  <div className="min-w-0">
                    <div className="truncate text-xs font-medium text-foreground">{svc.name}</div>
                    <div className="font-mono text-[10.5px] text-muted-foreground">
                      :{svc.port}
                    </div>
                  </div>
                  <Button
                    size="sm"
                    variant="outline"
                    className="h-6 px-2 text-[11px]"
                    disabled={starting}
                    onClick={() =>
                      void handleExpose(
                        svc.target_url || `localhost:${svc.port}`,
                        svc.name.toLowerCase().replace(/[^a-z0-9-]+/g, "-"),
                      )
                    }
                  >
                    Expose
                  </Button>
                </div>
              ))}
            </div>
          </section>
        ) : null}
      </div>

      {/* Drop overlay */}
      {draggingFolder ? (
        <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center gap-2 bg-popover/95">
          <FolderOpenIcon size={28} weight="duotone" className="text-brand-accent" />
          <span className="text-xs font-medium text-foreground">Drop folder to share</span>
        </div>
      ) : null}

      {/* Footer */}
      <footer className="flex shrink-0 items-center justify-between border-t border-border/50 px-3.5 py-2 text-[11px] text-muted-foreground">
        <button
          type="button"
          onClick={() => void ipc.quitUiKeepTunnels()}
          className="transition-colors hover:text-foreground"
        >
          Quit UI
        </button>
        <button
          type="button"
          onClick={() => void ipc.stopAllAndQuit()}
          className="transition-colors hover:text-destructive"
        >
          Stop All & Quit
        </button>
      </footer>
    </div>
  );
}
