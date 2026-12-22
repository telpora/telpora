import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  CaretUpDownIcon,
  CheckIcon,
  CloudIcon,
  GearSixIcon,
  GlobeHemisphereWestIcon,
  GlobeIcon,
  HardDrivesIcon,
  HouseIcon,
  MagnifyingGlassIcon,
  PlugsConnectedIcon,
  PlusIcon,
  SignOutIcon,
  StackIcon,
  TerminalWindowIcon,
  TrayIcon,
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
  ProxyWarningPayload,
  SavedStack,
  SavedTarget,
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
  StatusBadge,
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
import { NetworkPage, type NetworkSection } from "./pages/network";
import { SettingsPage, type SettingsPane } from "./pages/settings";
import { StacksPage } from "./pages/stacks";
import { TrafficPage } from "./pages/traffic";
import { TunnelsPage, type TunnelsMainTab } from "./pages/tunnels";

type ViewId =
  | "home"
  | "tunnels"
  | "traffic"
  | "stacks"
  | "domains"
  | "ports"
  | "regions"
  | "webhooks"
  | "settings";

export interface NavState {
  view: ViewId;
  tunnelId?: string | null;
  tunnelsTab?: TunnelsMainTab;
  trafficTab?: "stream" | "paused" | "rules";
  inspectorScope?: string | null;
  inspectorEntryId?: string | null;
  settingsPane?: SettingsPane;
}

const VIEW_TITLES: Record<ViewId, string> = {
  home: "Overview",
  tunnels: "Tunnels",
  traffic: "Traffic",
  stacks: "Stacks",
  domains: "Domains",
  ports: "TCP Ports",
  regions: "Regions",
  webhooks: "Webhooks",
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
  const [savedTargets, setSavedTargets] = useState<SavedTarget[]>([]);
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
    source?: string | null;
    savedTarget?: SavedTarget | null;
    defaultRemember?: boolean;
    isRunning?: boolean;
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
      const [h, profs, act, tuns, ents, st, pScopes, bps, pReqs, mks, svcs, cli, ai, pr, tgts, stks, prs] =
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
          ipc.listSavedTargets().catch(() => []),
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
      setSavedTargets(tgts);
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
    // Clean-slate drop of legacy localStorage recent static folders (ADR D28)
    try {
      window.localStorage.removeItem("telpora:recent-static-folders");
    } catch {
      // ignore storage errors in restricted webviews
    }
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
        if (evt.kind === "breakpoint_hit") {
          void ipc
            .getDesktopPrefs()
            .then((p) => {
              if (p.auto_focus_breakpoints) {
                setHistory((prev) => [...prev, { view: "traffic", trafficTab: "paused" }]);
                setHistoryIdx((idx) => idx + 1);
              }
            })
            .catch(() => {});
        }
      }
    }).then((u) => unsubs.push(u));

    void listenEvent<string>("profiles://updated", () => {
      void Promise.all([
        ipc.listProfiles().then(setProfiles),
        ipc.getActiveProfile().then(setActiveSnapshot).catch(() => setActiveSnapshot(null)),
        ipc.listSavedTargets().then(setSavedTargets).catch(() => {}),
        ipc.discoverLocalServices().then(setServices).catch(() => {}),
      ]).catch(() => {});
    }).then((u) => unsubs.push(u));

    void listenEvent<void>("targets://updated", () => {
      void Promise.all([
        ipc.listSavedTargets().then(setSavedTargets).catch(() => {}),
        ipc.discoverLocalServices().then(setServices).catch(() => {}),
      ]);
    }).then((u) => unsubs.push(u));

    void listenEvent<void>("daemon://rules-changed", refreshRules).then((u) => unsubs.push(u));
    void listenEvent<void>("stacks://updated", () => {
      void ipc.listSavedStacks().then(setSavedStacks).catch(() => {});
    }).then((u) => unsubs.push(u));
    void listenEvent<void>("presets://updated", () => {
      void ipc.listPresets(null, false).then(setPresets).catch(() => {});
    }).then((u) => unsubs.push(u));

    void listenEvent<{ tunnelId?: string }>("workbench://focus-tunnel", (evt) => {
      if (evt.tunnelId) {
        setHistory((prev) => [...prev, { view: "tunnels", tunnelId: evt.tunnelId }]);
        setHistoryIdx((idx) => idx + 1);
      }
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

    void listenEvent<{ kind: string; target_id?: string }>("app://notification-clicked", (evt) => {
      const target: NavState =
        evt.kind === "breakpoint"
          ? { view: "traffic", trafficTab: "paused" }
          : evt.kind === "5xx"
            ? { view: "traffic", trafficTab: "stream", inspectorEntryId: evt.target_id }
            : evt.kind === "disconnect" && evt.target_id
              ? { view: "tunnels", tunnelsTab: "active", tunnelId: evt.target_id }
              : { view: "tunnels" };
      setHistory((prev) => [...prev, target]);
      setHistoryIdx((idx) => idx + 1);
    }).then((u) => unsubs.push(u));

    void listenEvent<ProxyWarningPayload>("proxy://warning", (w) => {
      const notifId = `proxy-warn-${w.dismiss_key}`;
      setNotifications((prev) => {
        if (prev.some((n) => n.id === notifId)) return prev;
        return [
          {
            id: notifId,
            kind: "info" as const,
            title: w.title,
            body: `${w.file_hint}: ${w.fix_snippet} (${w.sample_url})`,
            targetId: w.tunnel_id,
            at: Date.now(),
            read: false,
            actions: [
              {
                label: "Copy 1-line fix",
                onClick: () => {
                  void navigator.clipboard?.writeText(w.fix_snippet);
                },
              },
              {
                label: "Dismiss forever",
                onClick: () => {
                  void ipc.dismissProxyWarning(w.dismiss_key).catch(() => {});
                  setNotifications((curr) => curr.filter((n) => n.id !== notifId));
                },
              },
            ],
          },
          ...prev,
        ].slice(0, 30);
      });
    }).then((u) => unsubs.push(u));

    return () => {
      for (const u of unsubs) u();
    };
  }, [hydrate, refreshRules]);

  const isAuthenticated =
    profiles.length > 0 &&
    (activeSnapshot?.auth_state === "authenticated" || activeSnapshot?.auth_state === "offline");
  const showFirstTimeSetup = isAuthenticated && prefs !== null && !prefs.onboarding_completed;
  const edition = activeSnapshot?.profile.edition ?? "cloud";
  const activeWorkspaceName =
    edition === "cloud"
      ? (activeSnapshot?.active_workspace?.name ?? "Telpora Cloud")
      : (activeSnapshot?.profile.name ?? "Self-Hosted");

  useEffect(() => {
    if (!isAuthenticated) {
      setLogoutConfirmOpen(false);
    }
  }, [isAuthenticated]);

  // Global Desktop Keyboard Shortcuts (Cmd/Ctrl+1..8, N, ,, K)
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
        navigate({ view: "domains" });
      } else if (key === "6") {
        e.preventDefault();
        navigate({ view: "ports" });
      } else if (key === "7" && edition === "cloud") {
        e.preventDefault();
        navigate({ view: "regions" });
      } else if (key === "8" && edition === "cloud") {
        e.preventDefault();
        navigate({ view: "webhooks" });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isAuthenticated, showFirstTimeSetup, navigate, edition]);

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

  const navigation: NavSection[] = useMemo(
    () => [
      {
        label: "Workbench",
        items: [
          {
            id: "home",
            label: "Overview",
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
            badgeTone: "accent",
            onClick: () =>
              navigate({
                view: "tunnels",
                tunnelsTab: "active",
                tunnelId: current.tunnelId ?? tunnels[0]?.id,
              }),
          },
          {
            id: "traffic",
            label: "Traffic",
            icon: <WaveformIcon weight={current.view === "traffic" ? "duotone" : "regular"} />,
            active: current.view === "traffic",
            badge: pausedRequests.length > 0 ? pausedRequests.length : undefined,
            badgeTone: "warning",
            onClick: () => navigate({ view: "traffic", trafficTab: "stream" }),
          },
          {
            id: "stacks",
            label: "Stacks",
            icon: <StackIcon weight={current.view === "stacks" ? "duotone" : "regular"} />,
            active: current.view === "stacks",
            onClick: () => navigate({ view: "stacks" }),
          },
        ],
      },
      {
        label: "Network",
        items: [
          {
            id: "domains",
            label: "Domains",
            icon: <GlobeIcon weight={current.view === "domains" ? "duotone" : "regular"} />,
            active: current.view === "domains",
            onClick: () => navigate({ view: "domains" }),
          },
          {
            id: "ports",
            label: "TCP Ports",
            icon: <TerminalWindowIcon weight={current.view === "ports" ? "duotone" : "regular"} />,
            active: current.view === "ports",
            onClick: () => navigate({ view: "ports" }),
          },
          ...(edition === "cloud"
            ? [
                {
                  id: "regions",
                  label: "Regions",
                  icon: (
                    <GlobeHemisphereWestIcon
                      weight={current.view === "regions" ? "duotone" : "regular"}
                    />
                  ),
                  active: current.view === "regions",
                  onClick: () => navigate({ view: "regions" }),
                },
                {
                  id: "webhooks",
                  label: "Webhooks",
                  icon: <TrayIcon weight={current.view === "webhooks" ? "duotone" : "regular"} />,
                  active: current.view === "webhooks",
                  onClick: () => navigate({ view: "webhooks" }),
                },
              ]
            : []),
        ],
      },
      {
        label: "System",
        items: [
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
    [current.view, current.tunnelId, tunnels, pausedRequests.length, edition, navigate],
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
        label: "Go to Overview",
        group: "Navigate",
        shortcut: formatShortcut("1"),
        onSelect: () => navigate({ view: "home" }),
      },
      {
        id: "nav-tunnels",
        label: "Go to Tunnels",
        group: "Navigate",
        shortcut: formatShortcut("2"),
        onSelect: () => navigate({ view: "tunnels", tunnelsTab: "active" }),
      },
      {
        id: "nav-detected",
        label: "Detected Local Services",
        group: "Navigate",
        onSelect: () => navigate({ view: "tunnels", tunnelsTab: "detected" }),
      },
      {
        id: "nav-folders",
        label: "Remembered Static Folders",
        group: "Navigate",
        onSelect: () => navigate({ view: "tunnels", tunnelsTab: "folders" }),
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
        id: "nav-domains",
        label: "Go to Domains",
        group: "Network",
        shortcut: formatShortcut("5"),
        onSelect: () => navigate({ view: "domains" }),
      },
      {
        id: "nav-ports",
        label: "Go to TCP Ports",
        group: "Network",
        shortcut: formatShortcut("6"),
        onSelect: () => navigate({ view: "ports" }),
      },
      ...(edition === "cloud"
        ? [
            {
              id: "nav-regions",
              label: "Go to Regions",
              group: "Network",
              shortcut: formatShortcut("7"),
              onSelect: () => navigate({ view: "regions" }),
            },
            {
              id: "nav-webhooks",
              label: "Go to Webhooks",
              group: "Network",
              shortcut: formatShortcut("8"),
              onSelect: () => navigate({ view: "webhooks" }),
            },
          ]
        : []),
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
        onSelect: () => navigate({ view: "tunnels", tunnelsTab: "active", tunnelId: t.id }),
      });
    }
    return items;
  }, [tunnels, edition, navigate]);

  const handleThemePreferenceChange = useCallback(async (nextPref: ThemePreference) => {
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
  }, []);

  const toggleTheme = useCallback(() => {
    const nextPref: ThemePreference = theme === "dark" ? "light" : "dark";
    void handleThemePreferenceChange(nextPref);
  }, [theme, handleThemePreferenceChange]);

  const sharedLogoutDialog = (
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
  );

  // Strict 3-State AuthGate: never render an empty workbench shell when unauthenticated
  if (hydrating || !isAuthenticated || showFirstTimeSetup) {
    return (
      <TooltipProvider>
        <AuthGate
          loading={hydrating}
          profiles={profiles}
          snapshot={activeSnapshot}
          prefs={prefs}
          cliStatus={cliStatus}
          theme={theme}
          onToggleTheme={toggleTheme}
          onAuthenticated={async (nextSnap) => {
            setActiveSnapshot(nextSnap);
            await hydrate();
          }}
          onSwitchProfile={async (profileName) => {
            await ipc.selectProfile(profileName);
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
        {sharedLogoutDialog}
        <Toaster position="bottom-right" />
      </TooltipProvider>
    );
  }

  return (
    <TooltipProvider>
      <AppShell
        variant="native"
        sidebarScrollKey="telpora:desktop-sidebar-scroll"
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
              <span className="text-[13px] font-semibold tracking-tight text-text-heading">
                {VIEW_TITLES[current.view]}
              </span>
              {activeSnapshot?.auth_state === "offline" ? (
                <StatusBadge status="warning" label="Offline" />
              ) : null}
            </div>
          ),
          right: (
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={() => setPaletteOpen(true)}
                title={`Command Palette (${formatShortcut("K")})`}
                className="flex h-7 items-center gap-1.5 rounded-lg bg-surface-recessed px-2.5 text-[11.5px] text-text-secondary transition-colors hover:bg-surface-hover hover:text-foreground"
              >
                <MagnifyingGlassIcon size={13} />
                <span className="font-mono text-[10.5px]">{formatShortcut("K")}</span>
              </button>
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
            </div>
          ),
        }}
        sidebarCta={(collapsed) => (
          <button
            type="button"
            onClick={() => setDrawer({ open: true, mode: "http", target: "3000" })}
            className={cn(
              "flex h-9 w-full items-center justify-center gap-1.5 rounded-xl bg-brand-accent text-xs font-semibold text-brand-accent-foreground transition-all hover:brightness-95 active:scale-[0.99]",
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
                "flex w-full items-center rounded-xl p-1.5 text-left transition-colors hover:bg-surface-hover outline-none",
                collapsed ? "justify-center" : "gap-2.5",
              )}
            >
              <div className="relative flex size-8 shrink-0 items-center justify-center rounded-lg bg-surface-active text-[11px] font-semibold text-text-heading">
                {getInitials(activeWorkspaceName)}
                <span
                  aria-hidden="true"
                  className={cn(
                    "absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full ring-2 ring-sidebar",
                    health?.ok ? "bg-success" : "bg-warning",
                  )}
                />
              </div>
              {!collapsed ? (
                <>
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-[12.5px] font-medium text-text-heading">
                      {activeWorkspaceName}
                    </div>
                    <div className="truncate text-[11px] text-text-muted">
                      {edition === "cloud"
                        ? (activeSnapshot?.whoami?.email ?? "Telpora Cloud")
                        : activeSnapshot?.profile.server_url.replace(/^https?:\/\//, "")}
                    </div>
                  </div>
                  <CaretUpDownIcon size={13} className="shrink-0 text-text-muted" />
                </>
              ) : null}
            </DropdownMenuTrigger>
            <DropdownMenuContent side="top" align="start" className="w-64">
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
                          <CloudIcon size={14} className="mr-2 shrink-0 text-text-muted" />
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
                          <CloudIcon size={14} className="mr-2 shrink-0 text-text-muted" />
                        ) : (
                          <HardDrivesIcon size={14} className="mr-2 shrink-0 text-text-muted" />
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
                <PlusIcon size={14} className="mr-2 text-text-muted" />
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
        {pausedRequests.length > 0 &&
        !(current.view === "traffic" && current.trafficTab === "paused") ? (
          <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-border-subtle bg-warning-soft px-5 py-2 text-xs">
            <div className="flex min-w-0 items-center gap-2">
              <span className="size-2 shrink-0 animate-pulse rounded-full bg-warning" />
              <span className="font-semibold text-text-heading">
                {pausedRequests.length} paused at breakpoint
              </span>
              <span className="hidden truncate font-mono text-[11px] text-text-secondary sm:inline">
                {pausedRequests[0].method} {pausedRequests[0].path}
              </span>
            </div>
            <div className="flex items-center gap-1.5">
              <Button
                size="xs"
                onClick={() => navigate({ view: "traffic", trafficTab: "paused" })}
              >
                Inspect
              </Button>
              <Button
                size="xs"
                variant="outline"
                onClick={async () => {
                  const count = await ipc.resolveAllPausedRequests(false);
                  refreshRules();
                  toast.success(`Forwarded ${count} paused item${count === 1 ? "" : "s"}`);
                }}
              >
                Forward All
              </Button>
              <Button
                size="xs"
                variant="ghost"
                className="text-text-secondary hover:bg-destructive-soft hover:text-destructive"
                onClick={async () => {
                  const count = await ipc.resolveAllPausedRequests(true);
                  refreshRules();
                  toast.success(`Dropped ${count} paused item${count === 1 ? "" : "s"}`);
                }}
              >
                Drop All
              </Button>
            </div>
          </div>
        ) : null}

        {current.view === "home" ? (
          <div className="telpora-view-enter min-h-0 flex-1 overflow-y-auto px-6 py-6">
            <div className="mx-auto max-w-[1160px]">
              <HomePage
                snapshot={activeSnapshot}
                edition={edition}
                health={health}
                cliStatus={cliStatus}
                tunnels={tunnels}
                entries={entries}
                services={services}
                savedTargets={savedTargets}
                savedStacks={savedStacks}
                stats={stats}
                pausedRequests={pausedRequests}
                breakpoints={breakpoints}
                mocks={mocks}
                onOpenDrawer={(mode, target) =>
                  setDrawer({
                    open: true,
                    mode,
                    target: target ?? "3000",
                    source: null,
                    savedTarget: null,
                    defaultRemember: false,
                    isRunning: false,
                  })
                }
                onSelectTunnel={(tunnelId) =>
                  navigate({ view: "tunnels", tunnelsTab: "active", tunnelId })
                }
                onOpenTunnelsTab={(tunnelsTab) => navigate({ view: "tunnels", tunnelsTab })}
                onInspectTunnel={(scopeKey, entryId) =>
                  navigate({
                    view: "traffic",
                    trafficTab: "stream",
                    inspectorScope: scopeKey,
                    inspectorEntryId: entryId ?? null,
                  })
                }
                onOpenPaused={() => navigate({ view: "traffic", trafficTab: "paused" })}
                onOpenRules={() => navigate({ view: "traffic", trafficTab: "rules" })}
                onOpenStacks={() => navigate({ view: "stacks" })}
                onOpenTraffic={() => navigate({ view: "traffic", trafficTab: "stream" })}
                onOpenMcp={() => navigate({ view: "settings", settingsPane: "mcp" })}
                onOpenDaemon={() => navigate({ view: "settings", settingsPane: "general" })}
                onShowQr={(url, label) => void handleShowQr(url, label)}
                onStopTunnel={handleStopTunnel}
                onTunnelStarted={(t) => {
                  void ipc.listTunnels().then(setTunnels).catch(() => {});
                  navigate({ view: "tunnels", tunnelsTab: "active", tunnelId: t.id });
                }}
                onRefreshStacks={() => {
                  void ipc.listSavedStacks().then(setSavedStacks).catch(() => {});
                  void ipc.listTunnels().then(setTunnels).catch(() => {});
                }}
              />
            </div>
          </div>
        ) : current.view === "tunnels" ? (
          <TunnelsPage
            tunnels={tunnels}
            entries={entries}
            services={services}
            savedTargets={savedTargets}
            selectedTunnelId={current.tunnelId}
            initialTab={current.tunnelsTab ?? "active"}
            onSelectTunnel={(id) => {
              setHistory((prev) =>
                prev.map((item, idx) => (idx === historyIdx ? { ...item, tunnelId: id } : item)),
              );
            }}
            onNewTunnel={(mode, target, options) =>
              setDrawer({
                open: true,
                mode: mode ?? "http",
                target: target ?? (mode === "tcp" ? "5432" : mode === "static" ? "" : "3000"),
                source: options?.source ?? null,
                savedTarget: options?.savedTarget ?? null,
                defaultRemember: options?.defaultRemember ?? false,
                isRunning: options?.isRunning ?? false,
              })
            }
            onRefreshServices={() => {
              void ipc.discoverLocalServices().then(setServices).catch(() => {});
            }}
            onStopTunnel={handleStopTunnel}
            onStopAll={handleStopAll}
            onTunnelStarted={(t) => {
              void ipc.listTunnels().then(setTunnels).catch(() => {});
              navigate({ view: "tunnels", tunnelsTab: "active", tunnelId: t.id });
            }}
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
            prefs={prefs}
            onPrefsChanged={setPrefs}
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
          <div className="telpora-view-enter min-h-0 flex-1 overflow-y-auto px-6 py-6">
            <div className="mx-auto max-w-[1220px]">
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
          </div>
        ) : current.view === "domains" ||
          current.view === "ports" ||
          current.view === "regions" ||
          current.view === "webhooks" ? (
          <div className="telpora-view-enter min-h-0 flex-1 overflow-y-auto px-6 py-6">
            <div className="mx-auto max-w-[1160px]">
              <NetworkPage
                section={current.view as NetworkSection}
                edition={edition}
                activeProfileName={activeSnapshot?.profile.name ?? null}
              />
            </div>
          </div>
        ) : (
          <div className="telpora-view-enter min-h-0 flex-1 overflow-y-auto px-6 py-6">
            <div className="mx-auto max-w-[1040px]">
              <SettingsPage
                initialPane={current.settingsPane ?? "general"}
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
            </div>
          </div>
        )}
      </AppShell>

      <TunnelDrawer
        open={drawer.open}
        onOpenChange={(open) => setDrawer((prev) => ({ ...prev, open }))}
        initialMode={drawer.mode}
        initialTarget={drawer.target}
        initialSource={drawer.source ?? null}
        savedTarget={drawer.savedTarget ?? null}
        defaultRemember={drawer.defaultRemember ?? false}
        isRunning={drawer.isRunning ?? false}
        edition={edition}
        activeProfileName={activeSnapshot?.profile.name ?? null}
        onStarted={(t) => {
          void ipc.listTunnels().then(setTunnels).catch(() => {});
          void ipc.listSavedTargets().then(setSavedTargets).catch(() => {});
          void ipc.discoverLocalServices().then(setServices).catch(() => {});
          navigate({ view: "tunnels", tunnelId: t.id });
        }}
        onTargetChanged={() => {
          void ipc.listSavedTargets().then(setSavedTargets).catch(() => {});
          void ipc.discoverLocalServices().then(setServices).catch(() => {});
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
              <span className="selectable truncate font-mono text-xs text-text-secondary">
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
          <div className="flex justify-center py-2">
            <div
              className="flex size-56 items-center justify-center overflow-hidden rounded-2xl bg-white p-[13px] shadow-xs [&>svg]:block [&>svg]:size-full"
              dangerouslySetInnerHTML={{ __html: qrModal.svg }}
            />
          </div>
        ) : null}
      </Modal>

      {sharedLogoutDialog}

      <Toaster position="bottom-right" />
    </TooltipProvider>
  );
}
