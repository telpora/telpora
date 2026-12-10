import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  CaretUpDownIcon,
  CheckIcon,
  CloudIcon,
  GearSixIcon,
  GlobeIcon,
  HardDrivesIcon,
  HouseIcon,
  MagnifyingGlassIcon,
  PlugsConnectedIcon,
  PlusIcon,
  SignOutIcon,
  StackIcon,
  WaveformIcon,
} from "@phosphor-icons/react";
import type {
  AiCopilotConfig,
  BreakpointRule,
  CapturedExchange,
  CliInstallStatus,
  DaemonHealth,
  DiscoveredService,
  ManagedTunnel,
  MockRule,
  PausedRequest,
  ProfileRecord,
  ProfileSnapshot,
  SavedStack,
  StackPresetRecord,
  TrafficStats,
} from "@telpora/shared";
import {
  AppShell,
  Button,
  CommandPalette,
  ConfirmDialog,
  CopyButton,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  Modal,
  Toaster,
  TooltipProvider,
  cn,
  toast,
  type CommandPaletteItem,
  type NavSection,
} from "@telpora/ui";
import { AuthGate } from "./components/auth-gate";
import {
  NotificationBell,
  type WorkbenchNotification,
} from "./components/notification-bell";
import { TunnelDrawer } from "./components/tunnel-drawer";
import { WindowControls } from "./components/window-controls";
import {
  ipc,
  listenEvent,
  openExternalUrl,
  type AppNotificationEvent,
  type DesktopPrefs,
  type InspectorEventPayload,
  type PlatformInfo,
} from "./lib/ipc";
import { formatShortcut, isMac } from "./lib/platform";
import {
  applyDomTheme,
  applySurfaceOpacityClass,
  getSavedThemePreference,
  normalizeThemePreference,
  resolveThemePreference,
  subscribeThemeChanges,
  type ResolvedTheme,
  type ThemePreference,
} from "./lib/theme";
import { setSentryCrashReporting } from "./lib/sentry";
import { HomePage } from "./pages/home";
import { NetworkPage } from "./pages/network";
import { SettingsPage, type SettingsPane } from "./pages/settings";
import { StacksPage } from "./pages/stacks";
import { TrafficPage } from "./pages/traffic";
import { TunnelsPage } from "./pages/tunnels";

type ViewId = "home" | "tunnels" | "traffic" | "stacks" | "network" | "settings";

interface NavState {
  view: ViewId;
  tunnelId?: string | null;
  trafficTab?: "stream" | "paused" | "rules";
  inspectorScope?: string | null;
  inspectorEntryId?: string | null;
  settingsPane?: SettingsPane;
}

const VIEW_TITLES: Record<ViewId, string> = {
  home: "Home",
  tunnels: "Tunnels",
  traffic: "Traffic",
  stacks: "Stacks",
  network: "Network",
  settings: "Settings",
};

function getInitials(label: string): string {
  const parts = label.trim().split(/[\s._-]+/).filter(Boolean);
  if (parts.length === 0) return "TP";
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return (parts[0][0] + parts[1][0]).toUpperCase();
}

export function App() {
  const [history, setHistory] = useState<NavState[]>([{ view: "home" }]);
  const [historyIdx, setHistoryIdx] = useState(0);
  const current = history[historyIdx] ?? { view: "home" as ViewId };

  const navigate = useCallback(
    (next: NavState) => {
      setHistory((prev) => [...prev.slice(0, historyIdx + 1), next]);
      setHistoryIdx((idx) => idx + 1);
    },
    [historyIdx],
  );

  const canGoBack = historyIdx > 0;
  const canGoForward = historyIdx < history.length - 1;

  // Theme (`"system"` | `"light"` | `"dark"` + live OS resolved theme)
  const [themePref, setThemePref] = useState<ThemePreference>(() => getSavedThemePreference());
  const themePrefRef = useRef<ThemePreference>(themePref);
  themePrefRef.current = themePref;
  const [theme, setTheme] = useState<ResolvedTheme>(() =>
    resolveThemePreference(getSavedThemePreference()),
  );
  const [platformInfo, setPlatformInfo] = useState<PlatformInfo | null>(null);

  useEffect(() => {
    const resolved = applyDomTheme(themePref);
    setTheme(resolved);
  }, [themePref]);

  useEffect(() => {
    void ipc
      .getPlatformInfo()
      .then((info) => {
        setPlatformInfo(info);
        applySurfaceOpacityClass(info.supports_vibrancy);
      })
      .catch(() => {});

    return subscribeThemeChanges(
      () => themePrefRef.current,
      (nextPref, nextResolved) => {
        setThemePref(nextPref);
        setTheme(nextResolved);
      },
    );
  }, []);

  // Live Daemon State
  const [hydrating, setHydrating] = useState(true);
  const [health, setHealth] = useState<DaemonHealth | null>(null);
  const [profiles, setProfiles] = useState<ProfileRecord[]>([]);
  const [activeSnapshot, setActiveSnapshot] = useState<ProfileSnapshot | null>(null);
  const [tunnels, setTunnels] = useState<ManagedTunnel[]>([]);
  const [entries, setEntries] = useState<CapturedExchange[]>([]);
  const [stats, setStats] = useState<TrafficStats | null>(null);
  const [pausedScopes, setPausedScopes] = useState<string[]>([]);
  const [breakpoints, setBreakpoints] = useState<BreakpointRule[]>([]);
  const [pausedRequests, setPausedRequests] = useState<PausedRequest[]>([]);
  const [mocks, setMocks] = useState<MockRule[]>([]);
  const [services, setServices] = useState<DiscoveredService[]>([]);
  const [cliStatus, setCliStatus] = useState<CliInstallStatus | null>(null);
  const [aiConfig, setAiConfig] = useState<AiCopilotConfig | null>(null);
  const [prefs, setPrefs] = useState<DesktopPrefs | null>(null);
  const [savedStacks, setSavedStacks] = useState<SavedStack[]>([]);
  const [presets, setPresets] = useState<StackPresetRecord[]>([]);
  const [generatedDecoderToml, setGeneratedDecoderToml] = useState<string | null>(null);

  // Overlays
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [notifications, setNotifications] = useState<WorkbenchNotification[]>([]);
  const [drawer, setDrawer] = useState<{
    open: boolean;
    mode: "http" | "static" | "tcp";
    target: string;
  }>({ open: false, mode: "http", target: "3000" });
  const [qrModal, setQrModal] = useState<{
    url: string;
    label: string;
    svg: string;
  } | null>(null);
  const [logoutConfirmOpen, setLogoutConfirmOpen] = useState(false);

  const hydrate = useCallback(async () => {
    try {
      await ipc.ensureDaemonRunning().catch(() => null);
      const [h, profs, act, tuns, ents, st, pScopes, bps, pReqs, mks, svcs, cli, ai, pr, stks, prs] =
        await Promise.all([
          ipc.getDaemonHealth().catch(() => null),
          ipc.listProfiles().catch(() => []),
          ipc.getActiveProfile().catch(() => null),
          ipc.listTunnels().catch(() => []),
          ipc.listInspectorEntries({ limit: 400 }).catch(() => []),
          ipc.getInspectorStats().catch(() => null),
          ipc.getPausedCaptures().catch(() => []),
          ipc.listBreakpointRules().catch(() => []),
          ipc.listPausedRequests().catch(() => []),
          ipc.listMockRules().catch(() => []),
          ipc.discoverLocalServices().catch(() => []),
          ipc.getCliInstallStatus().catch(() => null),
          ipc.getAiCopilotConfig().catch(() => null),
          ipc.getDesktopPrefs().catch(() => null),
          ipc.listSavedStacks().catch(() => []),
          ipc.listPresets(null, false).catch(() => []),
        ]);
      setHealth(h);
      setProfiles(profs);
      setActiveSnapshot(act);
      setTunnels(tuns);
      setEntries(ents);
      setStats(st);
      setPausedScopes(pScopes);
      setBreakpoints(bps);
      setPausedRequests(pReqs);
      setMocks(mks);
      setServices(svcs);
      setCliStatus(cli);
      setAiConfig(ai);
      setPrefs(pr);
      if (pr) {
        setSentryCrashReporting(pr.crash_reporting);
      }
      if (pr?.theme) {
        const pref = normalizeThemePreference(pr.theme);
        setThemePref(pref);
        setTheme(applyDomTheme(pref));
      }
      setSavedStacks(stks);
      setPresets(prs);
    } finally {
      setHydrating(false);
    }
  }, []);

  const refreshRules = useCallback(() => {
    void Promise.all([
      ipc.listBreakpointRules().then(setBreakpoints),
      ipc.listPausedRequests().then(setPausedRequests),
      ipc.listMockRules().then(setMocks),
      ipc.getInspectorStats().then(setStats),
    ]).catch(() => {});
  }, []);

  // Zero-polling Tauri push event subscriptions
  useEffect(() => {
    void hydrate();

    const unsubs: Array<() => void> = [];
    void listenEvent<ManagedTunnel[]>("tunnels://updated", (list) => {
      setTunnels(list);
      void ipc.getDaemonHealth().then(setHealth).catch(() => {});
    }).then((u) => unsubs.push(u));

    void listenEvent<InspectorEventPayload>("inspector://event", (evt) => {
      if (evt.kind === "entry_recorded" && evt.entry) {
        const recorded = evt.entry;
        setEntries((prev) => [recorded, ...prev.filter((e) => e.id !== recorded.id)].slice(0, 500));
        void ipc.getInspectorStats().then(setStats).catch(() => {});
      } else if (evt.kind === "entry_updated" && evt.entry) {
        const updated = evt.entry;
        setEntries((prev) => [updated, ...prev.filter((e) => e.id !== updated.id)].slice(0, 500));
        void ipc.getInspectorStats().then(setStats).catch(() => {});
      } else if (evt.kind === "cleared") {
        setEntries([]);
        void ipc.getInspectorStats().then(setStats).catch(() => {});
      } else if (evt.kind === "capture_paused_changed" && evt.paused_scopes) {
        setPausedScopes(evt.paused_scopes);
      } else if (evt.kind === "breakpoint_hit" || evt.kind === "breakpoint_resolved") {
        void ipc.listPausedRequests().then(setPausedRequests).catch(() => {});
      }
    }).then((u) => unsubs.push(u));

    void listenEvent<string>("profiles://updated", () => {
      void Promise.all([
        ipc.listProfiles().then(setProfiles),
        ipc.getActiveProfile().then(setActiveSnapshot).catch(() => setActiveSnapshot(null)),
      ]).catch(() => {});
    }).then((u) => unsubs.push(u));

    void listenEvent<void>("daemon://rules-changed", refreshRules).then((u) => unsubs.push(u));
    void listenEvent<void>("stacks://updated", () => {
      void ipc.listSavedStacks().then(setSavedStacks).catch(() => {});
    }).then((u) => unsubs.push(u));
    void listenEvent<void>("presets://updated", () => {
      void ipc.listPresets(null, false).then(setPresets).catch(() => {});
    }).then((u) => unsubs.push(u));

    void listenEvent<AppNotificationEvent>("app://notification", (evt) => {
      setNotifications((prev) =>
        [
          {
            id: `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
            kind: evt.kind,
            title: evt.title,
            body: evt.body,
            targetId: evt.target_id,
            at: Date.now(),
            read: false,
          },
          ...prev,
        ].slice(0, 30),
      );
    }).then((u) => unsubs.push(u));

    return () => {
      for (const u of unsubs) u();
    };
  }, [hydrate, refreshRules]);

  const isAuthenticated =
    profiles.length > 0 &&
    (activeSnapshot?.auth_state === "authenticated" || activeSnapshot?.auth_state === "offline");
  const showFirstTimeSetup = isAuthenticated && prefs !== null && !prefs.onboarding_completed;

  useEffect(() => {
    if (!isAuthenticated) {
      setLogoutConfirmOpen(false);
    }
  }, [isAuthenticated]);

  // Global Desktop Keyboard Shortcuts (Cmd/Ctrl+1..6, N, ,, K)
  useEffect(() => {
    if (!isAuthenticated || showFirstTimeSetup) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = isMac
        ? e.metaKey && !e.ctrlKey && !e.altKey
        : e.ctrlKey && !e.metaKey && !e.altKey;
      if (!mod) return;
      const key = e.key.toLowerCase();
      if (key === "k") {
        e.preventDefault();
        setPaletteOpen((open) => !open);
      } else if (key === "n") {
        e.preventDefault();
        setDrawer({ open: true, mode: "http", target: "3000" });
      } else if (key === ",") {
        e.preventDefault();
        navigate({ view: "settings", settingsPane: "general" });
      } else if (key === "1") {
        e.preventDefault();
        navigate({ view: "home" });
      } else if (key === "2") {
        e.preventDefault();
        navigate({ view: "tunnels" });
      } else if (key === "3") {
        e.preventDefault();
        navigate({ view: "traffic", trafficTab: "stream" });
      } else if (key === "4") {
        e.preventDefault();
        navigate({ view: "stacks" });
      } else if (key === "5") {
        e.preventDefault();
        navigate({ view: "network" });
      } else if (key === "6") {
        e.preventDefault();
        navigate({ view: "settings" });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isAuthenticated, showFirstTimeSetup, navigate]);

  const handleStopTunnel = useCallback(async (id: string) => {
    try {
      await ipc.stopTunnel(id);
      toast.success("Tunnel stopped");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleStopAll = useCallback(async () => {
    try {
      await ipc.stopAllTunnels();
      toast.success("All tunnels stopped");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleShowQr = useCallback(async (url: string, label: string) => {
    try {
      const svg = await ipc.renderTunnelQr(url);
      setQrModal({ url, label, svg });
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const edition = activeSnapshot?.profile.edition ?? "cloud";
  const activeWorkspaceName =
    edition === "cloud"
      ? (activeSnapshot?.active_workspace?.name ?? "Telpora Cloud")
      : (activeSnapshot?.profile.name ?? "Self-Hosted");

  const navigation: NavSection[] = useMemo(
    () => [
      {
        items: [
          {
            id: "home",
            label: "Home",
            icon: <HouseIcon weight={current.view === "home" ? "duotone" : "regular"} />,
            active: current.view === "home",
            onClick: () => navigate({ view: "home" }),
          },
          {
            id: "tunnels",
            label: "Tunnels",
            icon: <PlugsConnectedIcon weight={current.view === "tunnels" ? "duotone" : "regular"} />,
            active: current.view === "tunnels",
            badge: tunnels.length > 0 ? tunnels.length : undefined,
            onClick: () => navigate({ view: "tunnels", tunnelId: current.tunnelId ?? tunnels[0]?.id }),
          },
          {
            id: "traffic",
            label: "Traffic",
            icon: <WaveformIcon weight={current.view === "traffic" ? "duotone" : "regular"} />,
            active: current.view === "traffic",
            badge:
              pausedRequests.length > 0 ? (
                <span className="rounded-full bg-warning px-1.5 py-0.5 font-mono text-[10px] font-semibold text-warning-foreground tabular-nums">
                  {pausedRequests.length}
                </span>
              ) : undefined,
            onClick: () => navigate({ view: "traffic", trafficTab: "stream" }),
          },
          {
            id: "stacks",
            label: "Stacks",
            icon: <StackIcon weight={current.view === "stacks" ? "duotone" : "regular"} />,
            active: current.view === "stacks",
            onClick: () => navigate({ view: "stacks" }),
          },
          {
            id: "network",
            label: "Network",
            icon: <GlobeIcon weight={current.view === "network" ? "duotone" : "regular"} />,
            active: current.view === "network",
            onClick: () => navigate({ view: "network" }),
          },
          {
            id: "settings",
            label: "Settings",
            icon: <GearSixIcon weight={current.view === "settings" ? "duotone" : "regular"} />,
            active: current.view === "settings",
            onClick: () => navigate({ view: "settings" }),
          },
        ],
      },
    ],
    [current.view, current.tunnelId, tunnels, pausedRequests.length, navigate],
  );

  const paletteItems: CommandPaletteItem[] = useMemo(() => {
    const items: CommandPaletteItem[] = [
      {
        id: "new-tunnel",
        label: "New Tunnel",
        group: "Actions",
        shortcut: formatShortcut("N"),
        icon: <PlusIcon size={15} />,
        onSelect: () => setDrawer({ open: true, mode: "http", target: "3000" }),
      },
      {
        id: "nav-home",
        label: "Go to Home",
        group: "Navigate",
        shortcut: formatShortcut("1"),
        onSelect: () => navigate({ view: "home" }),
      },
      {
        id: "nav-tunnels",
        label: "Go to Tunnels",
        group: "Navigate",
        shortcut: formatShortcut("2"),
        onSelect: () => navigate({ view: "tunnels" }),
      },
      {
        id: "nav-traffic",
        label: "Go to Traffic",
        group: "Navigate",
        shortcut: formatShortcut("3"),
        onSelect: () => navigate({ view: "traffic", trafficTab: "stream" }),
      },
      {
        id: "nav-stacks",
        label: "Go to Stacks",
        group: "Navigate",
        shortcut: formatShortcut("4"),
        onSelect: () => navigate({ view: "stacks" }),
      },
      {
        id: "nav-network",
        label: "Go to Network",
        group: "Navigate",
        shortcut: formatShortcut("5"),
        onSelect: () => navigate({ view: "network" }),
      },
      {
        id: "nav-settings",
        label: "Open Settings",
        group: "Navigate",
        shortcut: formatShortcut(","),
        onSelect: () => navigate({ view: "settings" }),
      },
    ];
    for (const t of tunnels) {
      items.push({
        id: `tun-${t.id}`,
        label: `Inspect ${t.name}`,
        description: t.public_urls[0] ?? t.local_target,
        group: "Active Tunnels",
        onSelect: () => navigate({ view: "tunnels", tunnelId: t.id }),
      });
    }
    return items;
  }, [tunnels, navigate]);

  const handleThemePreferenceChange = useCallback(
    async (nextPref: ThemePreference) => {
      setThemePref(nextPref);
      const localResolved = applyDomTheme(nextPref);
      setTheme(localResolved);
      try {
        const resolved = await ipc.setWindowTheme(nextPref);
        setTheme(applyDomTheme(nextPref, resolved));
        setPrefs((prev) => (prev ? { ...prev, theme: nextPref } : prev));
      } catch {
        // Offline / non-Tauri browser preview still retains DOM theme.
      }
    },
    [],
  );

  const toggleTheme = useCallback(() => {
    const nextPref: ThemePreference = theme === "dark" ? "light" : "dark";
    void handleThemePreferenceChange(nextPref);
  }, [theme, handleThemePreferenceChange]);

  // Strict 3-State AuthGate: never render an empty workbench shell when unauthenticated
  if (hydrating || !isAuthenticated || showFirstTimeSetup) {
    return (
      <TooltipProvider>
        <AuthGate
          loading={hydrating}
          snapshot={activeSnapshot}
          prefs={prefs}
          cliStatus={cliStatus}
          theme={theme}
          onToggleTheme={toggleTheme}
          onAuthenticated={async (nextSnap) => {
            setActiveSnapshot(nextSnap);
            await hydrate();
          }}
          onFinishSetup={async (crashReporting) => {
            if (prefs) {
              setSentryCrashReporting(crashReporting);
              const saved = await ipc.saveDesktopPrefs({
                ...prefs,
                crash_reporting: crashReporting,
                onboarding_completed: true,
              });
              setPrefs(saved);
            }
          }}
          onCliInstalled={setCliStatus}
        />
        <ConfirmDialog
        open={logoutConfirmOpen}
        onOpenChange={setLogoutConfirmOpen}
        variant="destructive"
        title={`Sign out of ${edition === "cloud" ? "Telpora Cloud" : (activeSnapshot?.profile.name ?? "this server")}?`}
        description={(() => {
          const profileTunnels = tunnels.filter(
            (t) => t.profile === activeSnapshot?.profile.name,
          ).length;
          return profileTunnels > 0
            ? `${profileTunnels} active tunnel${profileTunnels === 1 ? "" : "s"} on this connection will be stopped and your session will be revoked.`
            : "Your session token will be revoked on the server and cleared from this device.";
        })()}
        confirmLabel="Sign out"
        onConfirm={async () => {
          const name = activeSnapshot?.profile.name;
          setLogoutConfirmOpen(false);
          if (!name) return;
          try {
            await ipc.logoutProfile(name);
            await hydrate();
            toast.success("Signed out");
          } catch (err) {
            toast.error(err instanceof Error ? err.message : String(err));
          }
        }}
      />

      <Toaster position="bottom-right" />
      </TooltipProvider>
    );
  }

  return (
    <TooltipProvider>
      <AppShell
        variant="native"
        navigation={navigation}
        theme={theme}
        onToggleTheme={toggleTheme}
        desktopTitlebar={{
          macosTrafficLights: isMac,
          draggable: true,
          windowControls: !isMac ? <WindowControls /> : undefined,
          canGoBack,
          canGoForward,
          onBack: () => setHistoryIdx((idx) => Math.max(0, idx - 1)),
          onForward: () => setHistoryIdx((idx) => Math.min(history.length - 1, idx + 1)),
          center: (
            <div className="flex items-center gap-2">
              <span className="text-[13px] font-medium text-foreground">
                {VIEW_TITLES[current.view]}
              </span>
              {activeSnapshot?.auth_state === "offline" ? (
                <span className="rounded-md bg-warning/15 px-1.5 py-0.5 text-[10.5px] font-medium text-warning">
                  Offline
                </span>
              ) : null}
            </div>
          ),
          right: (
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={() => setPaletteOpen(true)}
                title={`Command Palette (${formatShortcut("K")})`}
                className="flex h-7 items-center gap-1.5 rounded-md border border-border/50 bg-muted/40 px-2 text-[11.5px] text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
              >
                <MagnifyingGlassIcon size={13} />
                <span className="font-mono text-[10.5px]">{formatShortcut("K")}</span>
              </button>
              {notifications.length > 0 ? (
                <NotificationBell
                  items={notifications}
                  onMarkAllRead={() =>
                    setNotifications((prev) => prev.map((n) => ({ ...n, read: true })))
                  }
                  onClearAll={() => setNotifications([])}
                  onDismiss={(id) =>
                    setNotifications((prev) => prev.filter((n) => n.id !== id))
                  }
                  onSelect={(n) => {
                    if (n.kind === "breakpoint") {
                      navigate({ view: "traffic", trafficTab: "paused" });
                    } else if (n.kind === "5xx") {
                      navigate({ view: "traffic", trafficTab: "stream", inspectorEntryId: n.targetId });
                    } else {
                      navigate({ view: "tunnels" });
                    }
                  }}
                />
              ) : null}
            </div>
          ),
        }}
        sidebarCta={(collapsed) => (
          <button
            type="button"
            onClick={() => setDrawer({ open: true, mode: "http", target: "3000" })}
            className={cn(
              "flex h-8 w-full items-center justify-center gap-1.5 rounded-lg bg-brand-accent text-xs font-semibold text-brand-accent-foreground transition-all hover:brightness-95 active:scale-[0.99]",
              collapsed ? "px-0" : "px-3",
            )}
            title={`New Tunnel (${formatShortcut("N")})`}
          >
            <PlusIcon size={14} weight="bold" />
            {!collapsed ? <span>New Tunnel</span> : null}
          </button>
        )}
        sidebarFooter={(collapsed) => (
          <DropdownMenu>
            <DropdownMenuTrigger
              className={cn(
                "flex w-full items-center rounded-lg p-1.5 text-left transition-colors hover:bg-foreground/[0.06] outline-none",
                collapsed ? "justify-center" : "gap-2.5",
              )}
            >
              <div className="flex size-7 shrink-0 items-center justify-center rounded-md bg-foreground/[0.09] text-[11px] font-semibold text-foreground">
                {getInitials(activeWorkspaceName)}
              </div>
              {!collapsed ? (
                <>
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-[12.5px] font-medium text-foreground">
                      {activeWorkspaceName}
                    </div>
                    <div className="truncate text-[10.5px] text-muted-foreground">
                      {edition === "cloud"
                        ? (activeSnapshot?.whoami?.email ?? "Telpora Cloud")
                        : activeSnapshot?.profile.server_url.replace(/^https?:\/\//, "")}
                    </div>
                  </div>
                  <CaretUpDownIcon size={13} className="shrink-0 text-muted-foreground" />
                </>
              ) : null}
            </DropdownMenuTrigger>
            <DropdownMenuContent side="top" align="start" className="w-60">
              {edition === "cloud" && (activeSnapshot?.workspaces?.length ?? 0) > 0 ? (
                <>
                  <DropdownMenuGroup>
                    <DropdownMenuLabel>Workspaces</DropdownMenuLabel>
                    {(activeSnapshot?.workspaces ?? []).map((ws) => {
                      const active = activeSnapshot.active_workspace?.id === ws.id;
                      return (
                        <DropdownMenuItem
                          key={ws.id}
                          onClick={async () => {
                            await ipc.switchWorkspace(ws.id, activeSnapshot.profile.name);
                            await hydrate();
                            toast.success(`Switched to ${ws.name}`);
                          }}
                        >
                          <CloudIcon size={14} className="mr-2 shrink-0 text-muted-foreground" />
                          <span className="flex-1 truncate">{ws.name}</span>
                          {active ? <CheckIcon size={14} weight="bold" /> : null}
                        </DropdownMenuItem>
                      );
                    })}
                  </DropdownMenuGroup>
                  <DropdownMenuSeparator />
                </>
              ) : null}

              {profiles.length > 1 ? (
                <>
                  <DropdownMenuGroup>
                    <DropdownMenuLabel>Connections</DropdownMenuLabel>
                    {profiles.map((p) => (
                      <DropdownMenuItem
                        key={p.name}
                        onClick={async () => {
                          await ipc.selectProfile(p.name);
                          await hydrate();
                        }}
                      >
                        {p.edition === "cloud" ? (
                          <CloudIcon size={14} className="mr-2 shrink-0 text-muted-foreground" />
                        ) : (
                          <HardDrivesIcon size={14} className="mr-2 shrink-0 text-muted-foreground" />
                        )}
                        <span className="flex-1 truncate">
                          {p.edition === "cloud" ? "Telpora Cloud" : p.name}
                        </span>
                        {p.active ? <CheckIcon size={14} weight="bold" /> : null}
                      </DropdownMenuItem>
                    ))}
                  </DropdownMenuGroup>
                  <DropdownMenuSeparator />
                </>
              ) : null}

              <DropdownMenuItem
                onClick={() => navigate({ view: "settings", settingsPane: "connections" })}
              >
                <PlusIcon size={14} className="mr-2 text-muted-foreground" />
                <span>Manage connections…</span>
              </DropdownMenuItem>
              {activeSnapshot ? (
                <>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    onClick={() => setLogoutConfirmOpen(true)}
                    className="text-destructive focus:text-destructive"
                  >
                    <SignOutIcon size={14} className="mr-2" />
                    <span>Sign out</span>
                  </DropdownMenuItem>
                </>
              ) : null}
            </DropdownMenuContent>
          </DropdownMenu>
        )}
      >
        {current.view === "home" ? (
          <HomePage
            snapshot={activeSnapshot}
            edition={edition}
            tunnels={tunnels}
            services={services}
            stats={stats}
            pausedRequests={pausedRequests}
            onRefreshServices={() => {
              void ipc.discoverLocalServices().then(setServices).catch(() => {});
            }}
            onOpenDrawer={(mode, target) =>
              setDrawer({ open: true, mode, target: target ?? "3000" })
            }
            onSelectTunnel={(tunnelId) => navigate({ view: "tunnels", tunnelId })}
            onInspectTunnel={(scopeKey) =>
              navigate({ view: "traffic", trafficTab: "stream", inspectorScope: scopeKey })
            }
            onOpenPaused={() => navigate({ view: "traffic", trafficTab: "paused" })}
            onShowQr={(url, label) => void handleShowQr(url, label)}
            onStopTunnel={handleStopTunnel}
            onTunnelStarted={(t) => {
              void ipc.listTunnels().then(setTunnels).catch(() => {});
              navigate({ view: "tunnels", tunnelId: t.id });
            }}
          />
        ) : current.view === "tunnels" ? (
          <TunnelsPage
            tunnels={tunnels}
            entries={entries}
            selectedTunnelId={current.tunnelId}
            onSelectTunnel={(id) => {
              setHistory((prev) =>
                prev.map((item, idx) => (idx === historyIdx ? { ...item, tunnelId: id } : item)),
              );
            }}
            onNewTunnel={() => setDrawer({ open: true, mode: "http", target: "3000" })}
            onStopTunnel={handleStopTunnel}
            onStopAll={handleStopAll}
            onInspectTunnel={(scopeKey, entryId) =>
              navigate({
                view: "traffic",
                trafficTab: "stream",
                inspectorScope: scopeKey,
                inspectorEntryId: entryId ?? null,
              })
            }
            onShowQr={(url, label) => void handleShowQr(url, label)}
          />
        ) : current.view === "traffic" ? (
          <TrafficPage
            entries={entries}
            tunnels={tunnels}
            stats={stats}
            pausedScopes={pausedScopes}
            breakpoints={breakpoints}
            pausedRequests={pausedRequests}
            mocks={mocks}
            aiConfig={aiConfig}
            initialTab={current.trafficTab ?? "stream"}
            initialScopeFilter={current.inspectorScope}
            initialEntryId={current.inspectorEntryId}
            onSelectTunnel={(tunnelId) => navigate({ view: "tunnels", tunnelId })}
            onRefresh={() => {
              void Promise.all([
                ipc.listInspectorEntries({ limit: 400 }).then(setEntries),
                ipc.getInspectorStats().then(setStats),
              ]).catch(() => {});
            }}
            onRefreshRules={refreshRules}
            onSaveGeneratedDecoder={(toml) => {
              setGeneratedDecoderToml(toml);
              navigate({ view: "settings", settingsPane: "decoders" });
            }}
          />
        ) : current.view === "stacks" ? (
          <div className="telpora-view-enter min-h-0 flex-1 overflow-y-auto px-6 py-5">
            <StacksPage
              savedStacks={savedStacks}
              presets={presets}
              tunnels={tunnels}
              profiles={profiles}
              activeSnapshot={activeSnapshot}
              aiConfig={aiConfig}
              onRefreshStacks={() => {
                void ipc.listSavedStacks().then(setSavedStacks).catch(() => {});
                void ipc.listTunnels().then(setTunnels).catch(() => {});
              }}
              onRefreshPresets={(force) => {
                void ipc
                  .listPresets(activeSnapshot?.profile.name ?? null, force ?? false)
                  .then(setPresets)
                  .catch(() => {});
              }}
              onInspectStack={(scopeKey) =>
                navigate({ view: "traffic", trafficTab: "stream", inspectorScope: scopeKey })
              }
            />
          </div>
        ) : current.view === "network" ? (
          <NetworkPage
            edition={edition}
            activeProfileName={activeSnapshot?.profile.name ?? null}
          />
        ) : (
          <SettingsPage
            initialPane={current.settingsPane ?? "connections"}
            profiles={profiles}
            activeSnapshot={activeSnapshot}
            health={health}
            cliStatus={cliStatus}
            aiConfig={aiConfig}
            prefs={prefs}
            platformInfo={platformInfo}
            theme={theme}
            themePreference={themePref}
            initialDecoderToml={generatedDecoderToml}
            onToggleTheme={toggleTheme}
            onThemePreferenceChange={(next) => void handleThemePreferenceChange(next)}
            onClearInitialDecoder={() => setGeneratedDecoderToml(null)}
            onHydrate={hydrate}
            onPrefsChanged={setPrefs}
            onCliStatusChanged={setCliStatus}
            onAiConfigChanged={setAiConfig}
          />
        )}
      </AppShell>

      <TunnelDrawer
        open={drawer.open}
        onOpenChange={(open) => setDrawer((prev) => ({ ...prev, open }))}
        initialMode={drawer.mode}
        initialTarget={drawer.target}
        edition={edition}
        activeProfileName={activeSnapshot?.profile.name ?? null}
        onStarted={(t) => {
          void ipc.listTunnels().then(setTunnels).catch(() => {});
          navigate({ view: "tunnels", tunnelId: t.id });
        }}
      />

      <CommandPalette
        open={paletteOpen}
        onOpenChange={setPaletteOpen}
        items={paletteItems}
        placeholder="Jump to view, tunnel, or action…"
      />

      <Modal
        open={qrModal !== null}
        onOpenChange={(open) => {
          if (!open) setQrModal(null);
        }}
        title={qrModal?.label ?? "Tunnel QR"}
        footer={
          qrModal ? (
            <div className="flex w-full items-center justify-between gap-2">
              <span className="selectable truncate font-mono text-xs text-muted-foreground">
                {qrModal.url}
              </span>
              <div className="flex shrink-0 items-center gap-1.5">
                <CopyButton value={qrModal.url} size="sm" />
                <Button size="sm" variant="outline" onClick={() => void openExternalUrl(qrModal.url)}>
                  Open
                </Button>
              </div>
            </div>
          ) : null
        }
      >
        {qrModal ? (
          <div className="flex justify-center py-4">
            <div
              className="size-52 rounded-xl bg-white p-3"
              dangerouslySetInnerHTML={{ __html: qrModal.svg }}
            />
          </div>
        ) : null}
      </Modal>

      <ConfirmDialog
        open={logoutConfirmOpen}
        onOpenChange={setLogoutConfirmOpen}
        variant="destructive"
        title={`Sign out of ${edition === "cloud" ? "Telpora Cloud" : (activeSnapshot?.profile.name ?? "this server")}?`}
        description={(() => {
          const profileTunnels = tunnels.filter(
            (t) => t.profile === activeSnapshot?.profile.name,
          ).length;
          return profileTunnels > 0
            ? `${profileTunnels} active tunnel${profileTunnels === 1 ? "" : "s"} on this connection will be stopped and your session will be revoked.`
            : "Your session token will be revoked on the server and cleared from this device.";
        })()}
        confirmLabel="Sign out"
        onConfirm={async () => {
          const name = activeSnapshot?.profile.name;
          setLogoutConfirmOpen(false);
          if (!name) return;
          try {
            await ipc.logoutProfile(name);
            await hydrate();
            toast.success("Signed out");
          } catch (err) {
            toast.error(err instanceof Error ? err.message : String(err));
          }
        }}
      />

      <Toaster position="bottom-right" />
    </TooltipProvider>
  );
}
