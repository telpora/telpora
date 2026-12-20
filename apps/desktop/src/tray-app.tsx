import { useCallback, useEffect, useRef, useState } from "react";
import {
  ArrowClockwiseIcon,
  ArrowSquareOutIcon,
  CloudIcon,
  HardDrivesIcon,
  LightningIcon,
  PowerIcon,
  SpinnerGapIcon,
  StopCircleIcon,
} from "@phosphor-icons/react";
import type {
  DiscoveredService,
  ManagedTunnel,
  ProfileRecord,
  ProfileSnapshot,
} from "@telpora/shared";
import {
  AlertBanner,
  Badge,
  Button,
  CopyButton,
  Input,
  InputGroup,
  InputGroupActions,
  ProtocolBadge,
  ResourceList,
  ResourceRow,
  StatusBadge,
  StatusDot,
  TelporaMark,
  cn,
} from "@telpora/ui";
import { emitEvent, ipc, listenEvent, openExternalUrl } from "./lib/ipc";
import { isLinux } from "./lib/platform";
import {
  formatSourceLabel,
  isPortBasedSource,
  sortDiscoveredServices,
} from "./lib/services";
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
  const [scanningServices, setScanningServices] = useState(false);
  const [quickPort, setQuickPort] = useState("");
  const [starting, setStarting] = useState(false);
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

  const handleRescanServices = useCallback(async () => {
    setScanningServices(true);
    try {
      const svcs = await ipc.discoverLocalServices().catch(() => []);
      setServices(svcs);
    } finally {
      setScanningServices(false);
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

    let cancelled = false;
    const unsubs: Array<() => void> = [unsubTheme];
    const registerUnsub = (u: () => void) => {
      if (cancelled) {
        u();
      } else {
        unsubs.push(u);
      }
    };

    void listenEvent<ManagedTunnel[]>("tunnels://updated", (next) => {
      if (!cancelled) setTunnels(next);
    }).then(registerUnsub);
    void listenEvent<string>("profiles://updated", () => {
      if (!cancelled) void hydrate();
    }).then(registerUnsub);
    void listenEvent<void>("targets://updated", () => {
      if (!cancelled) {
        void ipc
          .discoverLocalServices()
          .then((svcs) => {
            if (!cancelled) setServices(svcs);
          })
          .catch(() => {});
      }
    }).then(registerUnsub);

    return () => {
      cancelled = true;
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

  const handleOpenWorkbench = async (tunnelId?: string) => {
    await ipc.hideTrayWindow().catch(() => {});
    await ipc.openMainWindow().catch(() => {});
    if (tunnelId) {
      await emitEvent("workbench://focus-tunnel", { tunnelId });
    }
  };

  const handleExpose = async (target: string, name?: string) => {
    const clean = target.trim();
    if (!clean) return;
    setError(null);
    setStarting(true);
    try {
      await ipc.startHttpTunnel({ target: clean, name: name ?? null, apply_saved: true });
      setQuickPort("");
      setTunnels(await ipc.listTunnels());
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setStarting(false);
    }
  };

  const handleExposeService = async (svc: DiscoveredService) => {
    if (svc.paused) return;
    setError(null);
    setStarting(true);
    try {
      if (svc.saved_target) {
        await ipc.startSavedTarget(svc.saved_target.id);
      } else {
        await ipc.startHttpTunnel({
          target: svc.target_url || `localhost:${svc.port}`,
          name: svc.name.toLowerCase().replace(/[^a-z0-9-]+/g, "-"),
          apply_saved: true,
        });
      }
      setTunnels(await ipc.listTunnels());
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setStarting(false);
    }
  };

  const shellClasses = cn(
    "relative flex h-dvh w-full flex-col overflow-hidden border border-border-subtle bg-popover/96 text-popover-foreground select-none",
    !isLinux && "rounded-2xl",
  );

  // Calm branded loading state prevents empty/auth flash during hydration
  if (hydrating) {
    return (
      <div className={shellClasses}>
        <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6">
          <div className="flex size-10 items-center justify-center rounded-2xl bg-surface-recessed">
            <TelporaMark className="size-5" />
          </div>
          <div className="flex items-center gap-2 text-xs text-text-secondary">
            <SpinnerGapIcon size={13} className="animate-spin" />
            <span>Starting Telpora…</span>
          </div>
        </div>
      </div>
    );
  }

  // Strict Unauthenticated Tray Gate
  if (!isAuthenticated) {
    return (
      <div className={cn(shellClasses, "justify-between p-5")}>
        <div className="flex flex-1 flex-col items-center justify-center text-center">
          <div className="mb-3.5 flex size-11 items-center justify-center rounded-2xl bg-surface-recessed">
            <TelporaMark className="size-5" />
          </div>
          <h1 className="text-[15px] font-semibold tracking-tight text-text-heading">
            Sign in to Telpora
          </h1>
          <p className="mt-1 max-w-[260px] text-xs leading-relaxed text-text-secondary">
            Connect Telpora Cloud or a self-hosted server to start exposing local ports.
          </p>

          <div className="mx-auto mt-5 w-full max-w-[300px] space-y-2">
            <button
              type="button"
              onClick={async () => {
                await handleOpenWorkbench();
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
              className="w-full justify-center"
              onClick={() => void handleOpenWorkbench()}
            >
              <HardDrivesIcon size={14} />
              Connect Self-Hosted Server
            </Button>
          </div>
        </div>

        <div className="flex items-center justify-end border-t border-border-subtle pt-2.5">
          <button
            type="button"
            onClick={() => void ipc.quitUiKeepTunnels()}
            className="inline-flex items-center gap-1 text-xs text-text-secondary transition-colors hover:text-foreground"
          >
            <PowerIcon size={13} />
            <span>Quit Telpora</span>
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className={cn(shellClasses)}>
      {/* Header */}
      <header className="flex shrink-0 items-center justify-between border-b border-border-subtle px-3.5 py-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <TelporaMark className="size-4 shrink-0" />
          <span className="truncate text-[13px] font-semibold tracking-tight text-text-heading">
            {activeLabel}
          </span>
          {snapshot?.auth_state === "offline" ? (
            <StatusBadge status="warning" label="Offline" />
          ) : null}
        </div>
        <button
          type="button"
          onClick={() => void handleOpenWorkbench()}
          className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-medium text-text-secondary transition-colors hover:bg-surface-hover hover:text-foreground"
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
        className="shrink-0 border-b border-border-subtle px-3.5 py-2.5"
      >
        <InputGroup size="sm">
          <Input
            type="text"
            value={quickPort}
            onChange={(e) => setQuickPort(e.target.value)}
            placeholder="Port or URL (e.g. 3000)"
            className="font-mono text-xs"
          />
          <InputGroupActions>
            <button
              type="submit"
              disabled={starting || !quickPort.trim()}
              className="flex h-6 shrink-0 items-center gap-1 rounded-md bg-brand-accent px-2.5 text-[11.5px] font-semibold text-brand-accent-foreground transition-all hover:brightness-95 disabled:opacity-45"
            >
              <LightningIcon size={11} weight="fill" />
              <span>Expose</span>
            </button>
          </InputGroupActions>
        </InputGroup>
      </form>

      {error ? (
        <div className="px-3.5 pt-2.5">
          <AlertBanner variant="destructive" title={error} />
        </div>
      ) : null}

      {/* Scrollable Body */}
      <div className="min-h-0 flex-1 space-y-4 overflow-y-auto px-3.5 py-3">
        {/* Active Tunnels */}
        <section className="space-y-1.5">
          <div className="flex items-center justify-between px-0.5 text-[11px] font-semibold tracking-wider text-text-hint uppercase">
            <span>Active Tunnels</span>
            {tunnels.length > 0 ? (
              <span className="font-mono tabular-nums">{tunnels.length}</span>
            ) : null}
          </div>
          {tunnels.length === 0 ? (
            <div className="rounded-xl bg-card px-3.5 py-4 text-center text-xs text-text-secondary">
              No active tunnels. Enter a port above.
            </div>
          ) : (
            <ResourceList className="rounded-xl">
              {tunnels.map((t) => {
                const url = t.public_urls[0] ?? "";
                const status =
                  t.status === "connected"
                    ? "active"
                    : t.status === "reconnecting"
                      ? "warning"
                      : "inactive";
                return (
                  <ResourceRow
                    key={t.id}
                    onClick={() => void handleOpenWorkbench(t.id)}
                    className="[&>div]:px-3 [&>div]:py-2.5"
                    title={
                      <span className="flex min-w-0 items-center gap-2 text-xs font-medium text-text-heading">
                        <StatusDot status={status} />
                        <span className="truncate">{t.name}</span>
                        <ProtocolBadge protocol={t.kind} />
                      </span>
                    }
                    subtitle={
                      <span className="truncate font-mono text-[11px] text-text-secondary">
                        {url.replace(/^https?:\/\//, "") || t.local_target}
                      </span>
                    }
                    actions={
                      <div className="flex items-center gap-0.5">
                        {url ? <CopyButton value={url} size="icon-xs" /> : null}
                        {url.startsWith("http") ? (
                          <button
                            type="button"
                            title="Open"
                            onClick={() => void openExternalUrl(url)}
                            className="flex size-6 items-center justify-center rounded-md text-text-muted transition-colors hover:bg-surface-hover hover:text-foreground"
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
                          className="flex size-6 items-center justify-center rounded-md text-text-muted transition-colors hover:bg-destructive-soft hover:text-destructive"
                        >
                          <StopCircleIcon size={14} />
                        </button>
                      </div>
                    }
                  />
                );
              })}
            </ResourceList>
          )}
        </section>

        {/* Detected Local Services */}
        <section className="space-y-1.5">
          <div className="flex items-center justify-between px-0.5">
            <span className="text-[11px] font-semibold tracking-wider text-text-hint uppercase">
              Local Services
            </span>
            <button
              type="button"
              disabled={scanningServices}
              onClick={() => void handleRescanServices()}
              className="inline-flex items-center gap-1 text-[11px] text-text-muted transition-colors hover:text-foreground disabled:opacity-50"
            >
              <ArrowClockwiseIcon
                size={11}
                className={scanningServices ? "animate-spin" : undefined}
              />
              <span>Scan</span>
            </button>
          </div>

          {services.length > 0 ? (
            <>
              <ResourceList className="rounded-xl">
                {sortDiscoveredServices(services)
                  .slice(0, 4)
                  .map((svc) => {
                    const portBased = isPortBasedSource(svc.source);
                    const isPaused = Boolean(svc.paused);
                    return (
                      <ResourceRow
                        key={svc.id}
                        className="[&>div]:px-3 [&>div]:py-2"
                        title={
                          <span className="flex min-w-0 items-center gap-1.5 text-xs font-medium">
                            <span className="truncate">{svc.name}</span>
                            {svc.source ? (
                              <Badge
                                variant="secondary"
                                className="shrink-0 px-1.5 py-0 font-mono text-[9.5px]"
                              >
                                {formatSourceLabel(svc.source)}
                              </Badge>
                            ) : null}
                            {svc.saved_target ? (
                              <Badge
                                variant="outline"
                                className="shrink-0 px-1.5 py-0 font-mono text-[9.5px]"
                              >
                                Saved
                              </Badge>
                            ) : null}
                          </span>
                        }
                        subtitle={
                          <span className="truncate font-mono text-[11px] text-text-secondary">
                            {portBased && svc.port ? `:${svc.port}` : svc.target_url}
                            {isPaused ? " · Paused" : ""}
                          </span>
                        }
                        actions={
                          <Button
                            size="xs"
                            variant="outline"
                            disabled={starting || isPaused}
                            title={isPaused ? "Site is paused" : undefined}
                            onClick={() => void handleExposeService(svc)}
                          >
                            Expose
                          </Button>
                        }
                      />
                    );
                  })}
              </ResourceList>
              {services.length > 4 ? (
                <button
                  type="button"
                  onClick={() => void handleOpenWorkbench()}
                  className="flex w-full items-center justify-center gap-1 py-1 text-[11px] text-text-muted transition-colors hover:text-foreground"
                >
                  <span>View all {services.length} services in Workbench</span>
                  <ArrowSquareOutIcon size={11} />
                </button>
              ) : null}
            </>
          ) : (
            <div className="rounded-xl bg-card px-3 py-3 text-center text-xs text-text-muted">
              No local dev servers detected.
            </div>
          )}
        </section>
      </div>

      {/* Footer */}
      <footer className="flex shrink-0 items-center justify-between border-t border-border-subtle px-3.5 py-2 text-[11.5px] text-text-secondary">
        <button
          type="button"
          onClick={() => void ipc.quitUiKeepTunnels()}
          className="transition-colors hover:text-foreground"
        >
          Quit (Keep Tunnels)
        </button>
        <button
          type="button"
          onClick={() => void ipc.stopAllAndQuit()}
          className="transition-colors hover:text-destructive"
        >
          Stop All &amp; Quit
        </button>
      </footer>
    </div>
  );
}
