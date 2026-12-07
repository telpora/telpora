import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ArrowSquareOutIcon,
  CaretUpDownIcon,
  CheckIcon,
  GearSixIcon,
  GlobeHemisphereWestIcon,
  GlobeIcon,
  HardDrivesIcon,
  HouseIcon,
  LightningIcon,
  MagnifyingGlassIcon,
  MoonIcon,
  PlugsConnectedIcon,
  PlusIcon,
  RobotIcon,
  ShieldIcon,
  StackIcon,
  SunIcon,
  TerminalWindowIcon,
  TrayIcon,
  UserCircleIcon,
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
  Badge,
  Button,
  CommandPalette,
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
  toast,
  type CommandPaletteItem,
  type NavSection,
} from "@telpora/ui";
import {
  NotificationBell,
  type WorkbenchNotification,
} from "./components/notification-bell";
import { QuickShareModal } from "./components/quick-share-modal";
import {
  ipc,
  listenEvent,
  openExternalUrl,
  pickFolderDialog,
  type AppNotificationEvent,
  type DesktopPrefs,
  type InspectorEventPayload,
} from "./lib/ipc";
import { DomainsPage } from "./pages/domains";
import { InboxPage } from "./pages/inbox";
import { InspectorPage } from "./pages/inspector";
import { InterceptPage } from "./pages/intercept";
import { McpPage } from "./pages/mcp";
import { OverviewPage } from "./pages/overview";
import { PortsPage } from "./pages/ports";
import { ProfilesPage } from "./pages/profiles";
import { RegionsPage } from "./pages/regions";
import { SettingsPage } from "./pages/settings";
import { StacksPage } from "./pages/stacks";
import { TunnelDetailPage } from "./pages/tunnel-detail";
import { TunnelsPage } from "./pages/tunnels";

type ViewId =
  | "overview"
  | "tunnels"
  | "tunnel-detail"
  | "inspector"
  | "intercept"
  | "stacks"
  | "profiles"
  | "domains"
  | "ports"
  | "regions"
  | "inbox"
  | "mcp"
  | "settings";

interface NavState {
  view: ViewId;
  tunnelId?: string | null;
  inspectorScope?: string | null;
  inspectorEntryId?: string | null;
}

function getInitials(label: string): string {
  const parts = label.trim().split(/[\s._-]+/).filter(Boolean);
  if (parts.length === 0) return "TP";
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return (parts[0][0] + parts[1][0]).toUpperCase();
}

export function App() {
  // Navigation history stack (< > desktop titlebar chevrons)
  const [history, setHistory] = useState<NavState[]>([{ view: "overview" }]);
  const [historyIdx, setHistoryIdx] = useState(0);
  const current = history[historyIdx] ?? { view: "overview" as ViewId };

  const navigate = useCallback(
    (next: NavState) => {
      setHistory((prev) => [...prev.slice(0, historyIdx + 1), next]);
      setHistoryIdx((idx) => idx + 1);
    },
    [historyIdx],
  );

  const canGoBack = historyIdx > 0;
  const canGoForward = historyIdx < history.length - 1;

  // Theme (persisted, respects saved/HTML class)
  const [theme, setTheme] = useState<"light" | "dark">(() => {
    if (typeof window !== "undefined") {
      try {
        const saved = localStorage.getItem("telpora-desktop-theme");
        if (saved === "light" || saved === "dark") return saved;
      } catch {
        // ignore
      }
      return document.documentElement.classList.contains("dark") ? "dark" : "light";
    }
    return "dark";
  });

  useEffect(() => {
    document.documentElement.classList.toggle("dark", theme === "dark");
    try {
      localStorage.setItem("telpora-desktop-theme", theme);
    } catch {
      // ignore
    }
  }, [theme]);

  // Live Daemon-backed State (Zero Polling)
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
  const [shareModal, setShareModal] = useState<{
    open: boolean;
    mode: "http" | "static" | "tcp";
    target: string;
  }>({ open: false, mode: "http", target: "3000" });

  // QR Modal
  const [qrModal, setQrModal] = useState<{
    url: string;
    label: string;
    svg: string;
  } | null>(null);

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
      setSavedStacks(stks);
      setPresets(prs);
    } catch {
      // Allow browser preview without Tauri runtime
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

  // Zero-polling Tauri push event subscriptions from telporad `/v1/events`
  useEffect(() => {
    void hydrate();

    const unsubs: Array<() => void> = [];
    void listenEvent<ManagedTunnel[]>("tunnels://updated", (list) => {
      setTunnels(list);
    }).then((u) => unsubs.push(u));

    void listenEvent<InspectorEventPayload>("inspector://event", (evt) => {
      if (evt.kind === "entry_recorded" && evt.entry) {
        const entry = evt.entry;
        setEntries((prev) => [entry, ...prev.filter((e) => e.id !== entry.id)].slice(0, 500));
        void ipc.getInspectorStats().then(setStats).catch(() => {});
      } else if (evt.kind === "entry_updated" && evt.entry) {
        const entry = evt.entry;
        setEntries((prev) => prev.map((e) => (e.id === entry.id ? entry : e)));
      } else if (evt.kind === "ws_frame" && evt.entry_id && evt.frame) {
        const { entry_id, frame } = evt;
        setEntries((prev) =>
          prev.map((e) =>
            e.id === entry_id ? { ...e, ws_frames: [...e.ws_frames, frame] } : e,
          ),
        );
      } else if (evt.kind === "sse_event" && evt.entry_id && evt.event) {
        const { entry_id, event } = evt;
        setEntries((prev) =>
          prev.map((e) =>
            e.id === entry_id ? { ...e, sse_events: [...e.sse_events, event] } : e,
          ),
        );
      } else if (evt.kind === "breakpoint_hit" && evt.paused) {
        const paused = evt.paused;
        setPausedRequests((prev) => [paused, ...prev.filter((p) => p.id !== paused.id)]);
      } else if (evt.kind === "breakpoint_resolved" && evt.pause_id) {
        const id = evt.pause_id;
        setPausedRequests((prev) => prev.filter((p) => p.id !== id));
      } else if (evt.kind === "cleared") {
        if (!evt.tunnel) {
          setEntries([]);
        } else {
          setEntries((prev) => prev.filter((e) => e.scope_key !== evt.tunnel));
        }
        void ipc.getInspectorStats().then(setStats).catch(() => {});
      } else if (evt.kind === "capture_paused_changed" && evt.paused_scopes) {
        setPausedScopes(evt.paused_scopes);
      }
    }).then((u) => unsubs.push(u));

    void listenEvent<unknown>("profiles://updated", () => {
      void Promise.all([
        ipc.listProfiles().then(setProfiles),
        ipc.getActiveProfile().then(setActiveSnapshot).catch(() => setActiveSnapshot(null)),
        ipc.listPresets(null, true).then(setPresets).catch(() => {}),
      ]).catch(() => {});
    }).then((u) => unsubs.push(u));

    void listenEvent<unknown>("daemon://rules-changed", () => {
      refreshRules();
    }).then((u) => unsubs.push(u));

    void listenEvent<unknown>("stacks://updated", () => {
      void ipc.listSavedStacks().then(setSavedStacks).catch(() => {});
    }).then((u) => unsubs.push(u));

    void listenEvent<unknown>("presets://updated", () => {
      void ipc.listPresets(null, false).then(setPresets).catch(() => {});
    }).then((u) => unsubs.push(u));

    void listenEvent<AppNotificationEvent>("app://notification", (evt) => {
      setNotifications((prev) =>
        [
          {
            id: `${Date.now()}-${Math.random()}`,
            kind: evt.kind,
            title: evt.title,
            body: evt.body,
            targetId: evt.target_id,
            at: Date.now(),
            read: false,
          },
          ...prev,
        ].slice(0, 40),
      );
      if (evt.kind === "breakpoint") {
        toast.warning(evt.title, { description: evt.body });
      } else if (evt.kind === "5xx" || evt.kind === "error") {
        toast.error(evt.title, { description: evt.body });
      }
    }).then((u) => unsubs.push(u));

    return () => {
      for (const u of unsubs) u();
    };
  }, [hydrate, refreshRules]);

  // Global Cmd+K / Ctrl+K shortcut for Command Palette
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const isCloud = activeSnapshot?.profile.edition === "cloud";
  const isMac =
    typeof navigator !== "undefined" && /Mac|iPhone|iPad/i.test(navigator.platform);

  const openQuickShare = (prefillTarget?: string, mode: "http" | "static" | "tcp" = "http") => {
    setShareModal({
      open: true,
      mode,
      target: prefillTarget ?? (mode === "static" ? "" : "3000"),
    });
  };

  const handleShareFolderPick = async () => {
    const folder = await pickFolderDialog("Select static folder to expose");
    if (!folder) return;
    try {
      const started = await ipc.startStaticFolderTunnel({
        folder_path: folder,
        spa: true,
      });
      handleTunnelStarted(started);
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleTunnelStarted = (started: ManagedTunnel) => {
    const url = started.public_urls[0];
    toast.success(`Tunnel active: ${started.name}`, {
      description: url || started.local_target,
      action: url
        ? {
            label: "Copy URL",
            onClick: () => void navigator.clipboard.writeText(url),
          }
        : undefined,
    });
    setNotifications((prev) =>
      [
        {
          id: `${Date.now()}-${started.id}`,
          kind: "success" as const,
          title: `Tunnel active: ${started.name}`,
          body: url || started.local_target,
          targetId: started.id,
          at: Date.now(),
          read: false,
          actions: [
            { label: "Inspect", onClick: () => navigate({ view: "tunnel-detail", tunnelId: started.id }) },
            ...(url
              ? [
                  {
                    label: "Copy URL",
                    onClick: () => {
                      void navigator.clipboard.writeText(url);
                      toast.success("Copied URL");
                    },
                  },
                  { label: "Open", onClick: () => void openExternalUrl(url) },
                ]
              : []),
          ],
        },
        ...prev,
      ].slice(0, 40),
    );
  };

  const handleShowQr = async (url: string, label: string) => {
    try {
      const svg = await ipc.renderTunnelQr(url);
      setQrModal({ url, label, svg });
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleInstallCli = async () => {
    try {
      const next = await ipc.installCliToPath();
      setCliStatus(next);
      toast.success("Installed `telpora` CLI into your PATH");
    } catch (err) {
      toast.error(String(err));
    }
  };

  const navigation: NavSection[] = useMemo(
    () => [
      {
        label: "Workbench",
        items: [
          {
            id: "overview",
            label: "Overview",
            icon: <HouseIcon size={17} weight={current.view === "overview" ? "duotone" : "regular"} />,
            active: current.view === "overview",
            onClick: () => navigate({ view: "overview" }),
          },
          {
            id: "tunnels",
            label: "Tunnels",
            icon: (
              <PlugsConnectedIcon
                size={17}
                weight={
                  current.view === "tunnels" || current.view === "tunnel-detail"
                    ? "duotone"
                    : "regular"
                }
              />
            ),
            active: current.view === "tunnels" || current.view === "tunnel-detail",
            badge: tunnels.length,
            onClick: () => navigate({ view: "tunnels" }),
          },
          {
            id: "inspector",
            label: "Inspector",
            icon: (
              <MagnifyingGlassIcon
                size={17}
                weight={current.view === "inspector" ? "duotone" : "regular"}
              />
            ),
            active: current.view === "inspector",
            badge: entries.length,
            onClick: () => navigate({ view: "inspector" }),
          },
          {
            id: "intercept",
            label: "Intercept",
            icon: (
              <ShieldIcon
                size={17}
                weight={current.view === "intercept" ? "duotone" : "regular"}
              />
            ),
            active: current.view === "intercept",
            badge:
              pausedRequests.length > 0 ? (
                <Badge variant="destructive" className="px-1.5 py-0 font-mono text-[10px]">
                  {pausedRequests.length}
                </Badge>
              ) : undefined,
            onClick: () => navigate({ view: "intercept" }),
          },
          {
            id: "stacks",
            label: "Stacks",
            icon: (
              <StackIcon
                size={17}
                weight={current.view === "stacks" ? "duotone" : "regular"}
              />
            ),
            active: current.view === "stacks",
            badge: savedStacks.length > 0 ? savedStacks.length : undefined,
            onClick: () => navigate({ view: "stacks" }),
          },
        ],
      },
      {
        label: isCloud ? "Cloud" : "Server",
        items: [
          {
            id: "profiles",
            label: "Profiles",
            icon: (
              <UserCircleIcon
                size={17}
                weight={current.view === "profiles" ? "duotone" : "regular"}
              />
            ),
            active: current.view === "profiles",
            onClick: () => navigate({ view: "profiles" }),
          },
          {
            id: "domains",
            label: "Domains",
            icon: (
              <GlobeIcon
                size={17}
                weight={current.view === "domains" ? "duotone" : "regular"}
              />
            ),
            active: current.view === "domains",
            onClick: () => navigate({ view: "domains" }),
          },
          {
            id: "ports",
            label: "TCP Ports",
            icon: (
              <HardDrivesIcon
                size={17}
                weight={current.view === "ports" ? "duotone" : "regular"}
              />
            ),
            active: current.view === "ports",
            onClick: () => navigate({ view: "ports" }),
          },
          ...(isCloud
            ? [
                {
                  id: "regions",
                  label: "Regions",
                  icon: (
                    <GlobeHemisphereWestIcon
                      size={17}
                      weight={current.view === "regions" ? "duotone" : "regular"}
                    />
                  ),
                  active: current.view === "regions",
                  onClick: () => navigate({ view: "regions" }),
                },
                {
                  id: "inbox",
                  label: "Offline Inbox",
                  icon: (
                    <TrayIcon
                      size={17}
                      weight={current.view === "inbox" ? "duotone" : "regular"}
                    />
                  ),
                  active: current.view === "inbox",
                  onClick: () => navigate({ view: "inbox" }),
                },
              ]
            : []),
        ],
      },
      {
        label: "AI & System",
        items: [
          {
            id: "mcp",
            label: "MCP & AI",
            icon: (
              <RobotIcon
                size={17}
                weight={current.view === "mcp" ? "duotone" : "regular"}
              />
            ),
            active: current.view === "mcp",
            onClick: () => navigate({ view: "mcp" }),
          },
          {
            id: "settings",
            label: "Settings",
            icon: (
              <GearSixIcon
                size={17}
                weight={current.view === "settings" ? "duotone" : "regular"}
              />
            ),
            active: current.view === "settings",
            onClick: () => navigate({ view: "settings" }),
          },
        ],
      },
    ],
    [current.view, tunnels.length, entries.length, pausedRequests.length, savedStacks.length, isCloud, navigate],
  );

  const paletteItems: CommandPaletteItem[] = useMemo(
    () => [
      {
        id: "action-share",
        label: "New Tunnel (HTTP / Static / TCP)",
        group: "Actions",
        shortcut: "New",
        icon: <LightningIcon className="size-4" />,
        onSelect: () => openQuickShare(),
      },
      {
        id: "action-folder",
        label: "Share Local Static Folder…",
        group: "Actions",
        icon: <PlusIcon className="size-4" />,
        onSelect: () => void handleShareFolderPick(),
      },
      {
        id: "nav-inspector",
        label: "Open Live Traffic Inspector",
        group: "Navigation",
        icon: <MagnifyingGlassIcon className="size-4" />,
        onSelect: () => navigate({ view: "inspector" }),
      },
      {
        id: "nav-intercept",
        label: "Open Breakpoints & Local Mocks",
        group: "Navigation",
        icon: <ShieldIcon className="size-4" />,
        onSelect: () => navigate({ view: "intercept" }),
      },
      {
        id: "nav-stacks",
        label: "Open Multi-Stack Studio (telpora.toml)",
        group: "Navigation",
        icon: <StackIcon className="size-4" />,
        onSelect: () => navigate({ view: "stacks" }),
      },
      {
        id: "nav-domains",
        label: "Manage Domains & Subdomains",
        group: "Navigation",
        icon: <GlobeIcon className="size-4" />,
        onSelect: () => navigate({ view: "domains" }),
      },
      {
        id: "nav-ports",
        label: "Manage TCP Port Allocations",
        group: "Navigation",
        icon: <HardDrivesIcon className="size-4" />,
        onSelect: () => navigate({ view: "ports" }),
      },
      {
        id: "nav-mcp",
        label: "MCP IDE Installer & BYOK AI Copilot",
        group: "Navigation",
        icon: <RobotIcon className="size-4" />,
        onSelect: () => navigate({ view: "mcp" }),
      },
      {
        id: "action-install-cli",
        label: "Install Bundled `telpora` CLI in PATH",
        group: "System",
        icon: <TerminalWindowIcon className="size-4" />,
        onSelect: () => void handleInstallCli(),
      },
      ...tunnels.map((t) => ({
        id: `tun-${t.id}`,
        label: `Tunnel: ${t.name}`,
        description: t.public_urls[0] ?? t.local_target,
        group: "Active Tunnels",
        icon: <PlugsConnectedIcon className="size-4" />,
        onSelect: () => navigate({ view: "tunnel-detail", tunnelId: t.id }),
      })),
    ],
    [tunnels, navigate],
  );

  const selectedTunnel = useMemo(
    () => tunnels.find((t) => t.id === current.tunnelId) ?? null,
    [tunnels, current.tunnelId],
  );

  const accountLabel =
    activeSnapshot?.whoami?.email ||
    activeSnapshot?.profile.name ||
    "Not configured";
  const accountSub = activeSnapshot
    ? `${activeSnapshot.profile.name} · ${activeSnapshot.profile.edition}`
    : health?.ok
      ? `telporad #${health.pid}`
      : "Daemon offline";
  const initials = getInitials(accountLabel);

  return (
    <TooltipProvider>
      <Toaster position="bottom-right" theme={theme} />

      <AppShell
        brandName="telpora"
        onBrandClick={() => navigate({ view: "overview" })}
        navigation={navigation}
        theme={theme}
        onToggleTheme={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
        desktopTitlebar={{
          macosTrafficLights: isMac,
          canGoBack,
          canGoForward,
          onBack: () => setHistoryIdx((i) => Math.max(0, i - 1)),
          onForward: () => setHistoryIdx((i) => Math.min(history.length - 1, i + 1)),
          right: (
            <div className="flex items-center gap-1">
              {pausedRequests.length > 0 && (
                <button
                  type="button"
                  onClick={() => navigate({ view: "intercept" })}
                  className="rounded-full bg-warning/15 px-2.5 py-0.5 text-[11px] font-medium text-warning transition-colors hover:bg-warning/25"
                >
                  {pausedRequests.length} paused
                </button>
              )}
              <NotificationBell
                items={notifications}
                onSelect={(item) => {
                  setNotifications((prev) =>
                    prev.map((n) => (n.id === item.id ? { ...n, read: true } : n)),
                  );
                  if (item.kind === "breakpoint") {
                    navigate({ view: "intercept" });
                  } else if (item.kind === "5xx" && item.targetId) {
                    navigate({ view: "inspector", inspectorEntryId: item.targetId });
                  } else if (item.kind === "success" && item.targetId) {
                    navigate({ view: "tunnel-detail", tunnelId: item.targetId });
                  } else {
                    navigate({ view: "tunnels" });
                  }
                }}
                onMarkAllRead={() =>
                  setNotifications((prev) => prev.map((n) => ({ ...n, read: true })))
                }
                onClearAll={() => setNotifications([])}
                onDismiss={(id) =>
                  setNotifications((prev) => prev.filter((n) => n.id !== id))
                }
              />
              <button
                type="button"
                onClick={() => setPaletteOpen(true)}
                title="Quick Command (⌘K)"
                className="inline-flex h-7 items-center rounded-full px-2.5 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
              >
                <kbd className="font-mono text-[11px] leading-none">⌘K</kbd>
              </button>
            </div>
          ),
        }}
        sidebarCta={(collapsed) => (
          <button
            type="button"
            title={collapsed ? "New Tunnel" : undefined}
            aria-label="New Tunnel"
            onClick={() => openQuickShare()}
            className={`inline-flex h-10 items-center justify-center rounded-xl bg-brand-accent text-[13.5px] font-semibold text-brand-accent-foreground transition-opacity hover:opacity-90 ${
              collapsed ? "w-11 px-0" : "w-full gap-2 px-3"
            }`}
          >
            <PlusIcon size={16} weight="bold" className="shrink-0" />
            {!collapsed && <span>New Tunnel</span>}
          </button>
        )}
        sidebarFooter={(collapsed) => (
          <DropdownMenu>
            <DropdownMenuTrigger
              render={
                <button
                  type="button"
                  title={collapsed ? accountLabel : undefined}
                  className={`group flex items-center rounded-xl py-1.5 text-left transition-colors hover:bg-foreground/[0.06] ${
                    collapsed ? "justify-center px-1.5" : "w-full gap-2.5 px-2"
                  }`}
                >
                  <span className="relative flex size-8 shrink-0 items-center justify-center rounded-full bg-foreground/[0.08] text-xs font-semibold text-foreground">
                    {initials}
                    <span
                      className={`absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full border-2 border-card ${
                        health?.ok ? "bg-success" : "bg-muted-foreground"
                      }`}
                    />
                  </span>
                  {!collapsed && (
                    <>
                      <span className="min-w-0 flex-1">
                        <span className="block truncate text-[13px] font-medium leading-tight text-foreground">
                          {accountLabel}
                        </span>
                        <span className="block truncate text-[11px] leading-tight text-muted-foreground">
                          {accountSub}
                        </span>
                      </span>
                      <CaretUpDownIcon className="size-3.5 shrink-0 text-muted-foreground transition-colors group-hover:text-foreground" />
                    </>
                  )}
                </button>
              }
            />
            <DropdownMenuContent
              align="start"
              side={collapsed ? "right" : "top"}
              sideOffset={8}
              className="w-64"
            >
              <DropdownMenuGroup>
                <DropdownMenuLabel className="py-2">
                  <div className="flex items-center justify-between gap-2">
                    <div className="min-w-0">
                      <p className="truncate text-xs font-semibold text-foreground">
                        {accountLabel}
                      </p>
                      <p className="truncate font-mono text-[10.5px] font-normal text-muted-foreground">
                        {activeSnapshot?.profile.server_url || "No active server"}
                      </p>
                    </div>
                    <Badge variant="outline" className="shrink-0 font-mono text-[10px]">
                      {health?.ok ? `PID ${health.pid}` : "offline"}
                    </Badge>
                  </div>
                </DropdownMenuLabel>
              </DropdownMenuGroup>

              {profiles.length > 0 && (
                <>
                  <DropdownMenuSeparator />
                  <DropdownMenuGroup>
                    <DropdownMenuLabel className="text-[10px] tracking-wider uppercase text-muted-foreground">
                      Switch Profile
                    </DropdownMenuLabel>
                    {profiles.map((p) => (
                      <DropdownMenuItem
                        key={p.name}
                        onClick={() =>
                          void ipc.selectProfile(p.name).then(() => {
                            toast.success(`Switched profile to '${p.name}'`);
                          })
                        }
                      >
                        <span className="flex-1 truncate font-medium">{p.name}</span>
                        <span className="font-mono text-[10px] text-muted-foreground">
                          {p.edition}
                        </span>
                        {p.active && <CheckIcon className="size-3.5 text-success" />}
                      </DropdownMenuItem>
                    ))}
                  </DropdownMenuGroup>
                </>
              )}

              <DropdownMenuSeparator />
              <DropdownMenuItem onClick={() => navigate({ view: "profiles" })}>
                <UserCircleIcon className="size-4" />
                <span>Manage Profiles &amp; Tokens</span>
              </DropdownMenuItem>
              <DropdownMenuItem onClick={() => navigate({ view: "settings" })}>
                <GearSixIcon className="size-4" />
                <span>Settings &amp; Daemon</span>
              </DropdownMenuItem>
              <DropdownMenuItem
                onClick={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
              >
                {theme === "dark" ? <SunIcon className="size-4" /> : <MoonIcon className="size-4" />}
                <span>{theme === "dark" ? "Switch to Light Mode" : "Switch to Dark Mode"}</span>
              </DropdownMenuItem>
              {activeSnapshot?.profile.server_url && (
                <DropdownMenuItem
                  onClick={() => void openExternalUrl(activeSnapshot.profile.server_url)}
                >
                  <ArrowSquareOutIcon className="size-4" />
                  <span>Open Web Console</span>
                </DropdownMenuItem>
              )}
            </DropdownMenuContent>
          </DropdownMenu>
        )}
      >
        {current.view === "overview" && (
          <OverviewPage
            health={health}
            profileSnapshot={activeSnapshot}
            tunnels={tunnels}
            entries={entries}
            paused={pausedRequests}
            stats={stats}
            services={services}
            cliStatus={cliStatus}
            onQuickShare={(target) => openQuickShare(target, "http")}
            onShareFolder={() => void handleShareFolderPick()}
            onOpenTunnel={(id) => navigate({ view: "tunnel-detail", tunnelId: id })}
            onInspectEntry={(entryId) =>
              navigate({ view: "inspector", inspectorEntryId: entryId })
            }
            onStopTunnel={(id) => void ipc.stopTunnel(id)}
            onShowQr={(url, label) => void handleShowQr(url, label)}
            onNavigate={(view) => navigate({ view: view as ViewId })}
            onInstallCli={() => void handleInstallCli()}
            onRefresh={() => void hydrate()}
          />
        )}

        {current.view === "tunnels" && (
          <TunnelsPage
            tunnels={tunnels}
            onQuickShare={() => openQuickShare()}
            onOpenTunnel={(id) => navigate({ view: "tunnel-detail", tunnelId: id })}
            onInspectTunnel={(scopeKey) =>
              navigate({ view: "inspector", inspectorScope: scopeKey })
            }
            onStopTunnel={(id) => void ipc.stopTunnel(id)}
            onStopAll={() => void ipc.stopAllTunnels()}
            onShowQr={(url, label) => void handleShowQr(url, label)}
          />
        )}

        {current.view === "tunnel-detail" && (
          <TunnelDetailPage
            tunnel={selectedTunnel}
            entries={entries}
            stats={stats}
            pausedScopes={pausedScopes}
            aiConfig={aiConfig}
            onBack={() => navigate({ view: "tunnels" })}
            onStop={(id) => void ipc.stopTunnel(id)}
            onShowQr={(url, label) => void handleShowQr(url, label)}
            onRefresh={() => void hydrate()}
          />
        )}

        {current.view === "inspector" && (
          <InspectorPage
            entries={entries}
            tunnels={tunnels}
            stats={stats}
            pausedScopes={pausedScopes}
            aiConfig={aiConfig}
            initialScopeFilter={current.inspectorScope}
            initialEntryId={current.inspectorEntryId}
            onOpenTunnelDetail={(id) => navigate({ view: "tunnel-detail", tunnelId: id })}
            onRefresh={() => void hydrate()}
            onSaveGeneratedDecoder={(toml) => {
              setGeneratedDecoderToml(toml);
              navigate({ view: "settings" });
            }}
          />
        )}

        {current.view === "intercept" && (
          <InterceptPage
            breakpoints={breakpoints}
            paused={pausedRequests}
            mocks={mocks}
            aiConfig={aiConfig}
            onRefresh={refreshRules}
          />
        )}

        {current.view === "stacks" && (
          <StacksPage
            savedStacks={savedStacks}
            presets={presets}
            tunnels={tunnels}
            profiles={profiles}
            activeSnapshot={activeSnapshot}
            aiConfig={aiConfig}
            onRefreshStacks={() => void ipc.listSavedStacks().then(setSavedStacks).catch(() => {})}
            onRefreshPresets={(force = false) =>
              void ipc
                .listPresets(activeSnapshot?.profile.name, force)
                .then(setPresets)
                .catch(() => {})
            }
            onInspectStack={(scopeKey) =>
              navigate({ view: "inspector", inspectorScope: scopeKey })
            }
          />
        )}

        {current.view === "profiles" && (
          <ProfilesPage
            profiles={profiles}
            activeSnapshot={activeSnapshot}
            onRefresh={() => void hydrate()}
          />
        )}

        {current.view === "domains" && (
          <DomainsPage
            activeSnapshot={activeSnapshot}
            onStartTunnel={() => openQuickShare(undefined, "http")}
          />
        )}

        {current.view === "ports" && (
          <PortsPage
            activeSnapshot={activeSnapshot}
            onStartTcpTunnel={(target) => openQuickShare(target, "tcp")}
          />
        )}

        {current.view === "regions" && (
          <RegionsPage activeProfileName={activeSnapshot?.profile.name} />
        )}

        {current.view === "inbox" && (
          <InboxPage activeProfileName={activeSnapshot?.profile.name} />
        )}

        {current.view === "mcp" && (
          <McpPage
            aiConfig={aiConfig}
            onAiConfigChanged={() => void ipc.getAiCopilotConfig().then(setAiConfig)}
          />
        )}

        {current.view === "settings" && (
          <SettingsPage
            health={health}
            cliStatus={cliStatus}
            prefs={prefs}
            initialDecoderToml={generatedDecoderToml}
            onRefreshSystem={() => void hydrate()}
          />
        )}
      </AppShell>

      {/* Cmd+K Command Palette */}
      <CommandPalette
        open={paletteOpen}
        onOpenChange={setPaletteOpen}
        items={paletteItems}
      />

      {/* Full Quick Share Modal */}
      <QuickShareModal
        open={shareModal.open}
        onOpenChange={(open) => setShareModal((s) => ({ ...s, open }))}
        profiles={profiles}
        services={services}
        initialMode={shareModal.mode}
        initialTarget={shareModal.target}
        onStarted={handleTunnelStarted}
      />

      {/* QR Code Modal */}
      <Modal
        open={Boolean(qrModal)}
        onOpenChange={(open) => {
          if (!open) setQrModal(null);
        }}
        title={qrModal ? `Scan QR — ${qrModal.label}` : "QR Code"}
        description={qrModal?.url}
        footer={
          qrModal ? (
            <div className="flex justify-end gap-2">
              <CopyButton value={qrModal.url} />
              <Button onClick={() => setQrModal(null)}>Done</Button>
            </div>
          ) : null
        }
      >
        {qrModal && (
          <div className="flex justify-center p-4">
            <div
              className="overflow-hidden rounded-xl border border-border bg-white p-3"
              dangerouslySetInnerHTML={{ __html: qrModal.svg }}
            />
          </div>
        )}
      </Modal>
    </TooltipProvider>
  );
}
