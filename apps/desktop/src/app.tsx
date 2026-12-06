import * as React from "react";
import {
  CreditCardIcon,
  GearIcon,
  GlobeHemisphereWestIcon,
  PlugsConnectedIcon,
  ShareNetworkIcon,
  ShieldCheckIcon,
  TerminalWindowIcon,
  TrayIcon,
  UsersThreeIcon,
  UserSwitchIcon,
} from "@phosphor-icons/react";
import {
  AppShell,
  Badge,
  SelectInput,
  StatusBadge,
  Toaster,
  TooltipProvider,
  toast,
  type NavSection,
} from "@telpora/ui";
import {
  getCapabilities,
  getMcpPolicy,
  listProfiles,
  listTunnels,
  selectProfile,
  type LocalTunnel,
  type McpPolicyState,
  type ProfileRecord,
  type ProfileSnapshot,
} from "./lib/ipc";
import { CloudPanelPage, type CloudSectionId } from "./pages/cloud-panel";
import { InspectorPage } from "./pages/inspector";
import { McpPage } from "./pages/mcp";
import { ProfilesPage } from "./pages/profiles";
import { SettingsPage } from "./pages/settings";
import { TunnelsPage } from "./pages/tunnels";

type RouteId =
  | "tunnels"
  | "inspector"
  | "mcp"
  | "profiles"
  | "settings"
  | CloudSectionId;

const CLOUD_ROUTES = new Set<RouteId>([
  "regions",
  "inbox",
  "fanout",
  "teams",
  "billing",
]);

export function App() {
  const [profiles, setProfiles] = React.useState<ProfileRecord[]>([]);
  const [snapshot, setSnapshot] = React.useState<ProfileSnapshot | null>(null);
  const [tunnels, setTunnels] = React.useState<LocalTunnel[]>([]);
  const [mcpPolicy, setMcpPolicy] = React.useState<McpPolicyState | null>(null);
  const [inspectorPort, setInspectorPort] = React.useState(4040);

  const [history, setHistory] = React.useState<RouteId[]>(["tunnels"]);
  const [historyIdx, setHistoryIdx] = React.useState(0);
  const currentRoute = history[historyIdx] ?? "tunnels";

  const [theme, setTheme] = React.useState<"light" | "dark">(() =>
    typeof document !== "undefined" &&
    document.documentElement.classList.contains("dark")
      ? "dark"
      : "light",
  );

  const refreshAll = React.useCallback(async () => {
    const [nextProfiles, nextSnapshot, nextTunnels, nextPolicy] =
      await Promise.all([
        listProfiles(),
        getCapabilities(),
        listTunnels(),
        getMcpPolicy(),
      ]);
    setProfiles(nextProfiles);
    setSnapshot(nextSnapshot);
    setTunnels(nextTunnels);
    setMcpPolicy(nextPolicy);
  }, []);

  React.useEffect(() => {
    void refreshAll();
  }, [refreshAll]);

  const navigate = React.useCallback(
    (next: RouteId) => {
      if (next === currentRoute) return;
      setHistory((prev) => [...prev.slice(0, historyIdx + 1), next]);
      setHistoryIdx((idx) => idx + 1);
    },
    [currentRoute, historyIdx],
  );

  const handleSelectProfile = React.useCallback(
    async (name: string) => {
      try {
        const nextSnapshot = await selectProfile(name);
        setSnapshot(nextSnapshot);
        // If switching to self-hosted `server` while on a Cloud-only view, return to Tunnels.
        if (
          nextSnapshot.capabilities.edition === "server" &&
          CLOUD_ROUTES.has(currentRoute)
        ) {
          navigate("tunnels");
        }
        toast.success(
          `Switched to "${nextSnapshot.profile.name}" (${nextSnapshot.capabilities.edition})`,
        );
      } catch (err) {
        toast.error(err instanceof Error ? err.message : "Failed to switch profile");
      }
    },
    [currentRoute, navigate],
  );

  const toggleTheme = () => {
    const next: "light" | "dark" = theme === "dark" ? "light" : "dark";
    setTheme(next);
    document.documentElement.classList.toggle("dark", next === "dark");
    try {
      localStorage.setItem("telpora-desktop-theme", next);
    } catch {
      // ignore storage errors
    }
  };

  const isCloud = snapshot?.capabilities.edition === "cloud";
  const features = new Set(snapshot?.capabilities.features ?? []);

  const navigation: NavSection[] = React.useMemo(() => {
    const sections: NavSection[] = [
      {
        label: "Workbench",
        items: [
          {
            id: "tunnels",
            label: "Tunnels",
            active: currentRoute === "tunnels",
            icon: (
              <PlugsConnectedIcon
                size={18}
                weight={currentRoute === "tunnels" ? "duotone" : "regular"}
              />
            ),
            badge:
              tunnels.length > 0 ? (
                <Badge variant="secondary" className="font-mono text-[10px]">
                  {tunnels.length}
                </Badge>
              ) : undefined,
            onClick: () => navigate("tunnels"),
          },
          {
            id: "inspector",
            label: "Inspector",
            active: currentRoute === "inspector",
            icon: (
              <TerminalWindowIcon
                size={18}
                weight={currentRoute === "inspector" ? "duotone" : "regular"}
              />
            ),
            onClick: () => navigate("inspector"),
          },
          {
            id: "mcp",
            label: "MCP Security",
            active: currentRoute === "mcp",
            icon: (
              <ShieldCheckIcon
                size={18}
                weight={currentRoute === "mcp" ? "duotone" : "regular"}
              />
            ),
            onClick: () => navigate("mcp"),
          },
          {
            id: "profiles",
            label: "Profiles",
            active: currentRoute === "profiles",
            icon: (
              <UserSwitchIcon
                size={18}
                weight={currentRoute === "profiles" ? "duotone" : "regular"}
              />
            ),
            onClick: () => navigate("profiles"),
          },
          {
            id: "settings",
            label: "Settings",
            active: currentRoute === "settings",
            icon: (
              <GearIcon
                size={18}
                weight={currentRoute === "settings" ? "duotone" : "regular"}
              />
            ),
            onClick: () => navigate("settings"),
          },
        ],
      },
    ];

    // Cloud-only tabs are automatically hidden when connected to self-hosted `server`.
    if (isCloud) {
      const cloudItems: NavSection["items"] = [];
      if (features.has("regions")) {
        cloudItems.push({
          id: "regions",
          label: "Regions",
          active: currentRoute === "regions",
          icon: (
            <GlobeHemisphereWestIcon
              size={18}
              weight={currentRoute === "regions" ? "duotone" : "regular"}
            />
          ),
          onClick: () => navigate("regions"),
        });
      }
      if (features.has("inbox")) {
        cloudItems.push({
          id: "inbox",
          label: "Cloud Inbox",
          active: currentRoute === "inbox",
          icon: (
            <TrayIcon
              size={18}
              weight={currentRoute === "inbox" ? "duotone" : "regular"}
            />
          ),
          onClick: () => navigate("inbox"),
        });
      }
      if (features.has("fanout")) {
        cloudItems.push({
          id: "fanout",
          label: "Fan-Out",
          active: currentRoute === "fanout",
          icon: (
            <ShareNetworkIcon
              size={18}
              weight={currentRoute === "fanout" ? "duotone" : "regular"}
            />
          ),
          onClick: () => navigate("fanout"),
        });
      }
      if (features.has("teams")) {
        cloudItems.push({
          id: "teams",
          label: "Team",
          active: currentRoute === "teams",
          icon: (
            <UsersThreeIcon
              size={18}
              weight={currentRoute === "teams" ? "duotone" : "regular"}
            />
          ),
          onClick: () => navigate("teams"),
        });
      }
      if (features.has("billing")) {
        cloudItems.push({
          id: "billing",
          label: "Billing",
          active: currentRoute === "billing",
          icon: (
            <CreditCardIcon
              size={18}
              weight={currentRoute === "billing" ? "duotone" : "regular"}
            />
          ),
          onClick: () => navigate("billing"),
        });
      }

      if (cloudItems.length > 0) {
        sections.push({ label: "Cloud", items: cloudItems });
      }
    }

    return sections;
  }, [currentRoute, isCloud, features, navigate, tunnels.length]);

  const profileOptions = React.useMemo(
    () =>
      profiles.map((p) => ({
        value: p.name,
        label: `${p.name} (${p.edition})`,
      })),
    [profiles],
  );

  return (
    <TooltipProvider>
      <Toaster position="bottom-right" theme={theme} />
      <AppShell
        brandName="telpora"
        theme={theme}
        onToggleTheme={toggleTheme}
        navigation={navigation}
        desktopTitlebar={{
          canGoBack: historyIdx > 0,
          canGoForward: historyIdx < history.length - 1,
          onBack: () => setHistoryIdx((i) => Math.max(0, i - 1)),
          onForward: () => setHistoryIdx((i) => Math.min(history.length - 1, i + 1)),
          center: snapshot ? (
            <div className="flex items-center gap-2">
              <span className="font-mono text-xs">{snapshot.profile.name}</span>
              <StatusBadge
                status={isCloud ? "info" : "active"}
                label={isCloud ? "Cloud" : "Server"}
              />
            </div>
          ) : (
            "Telpora Desktop"
          ),
        }}
        sidebarFooter={
          snapshot ? (
            <div className="space-y-2">
              <SelectInput
                name="active_profile"
                label="Active Profile"
                value={snapshot.profile.name}
                onChange={(name) => void handleSelectProfile(name)}
                options={profileOptions}
              />
              <div className="truncate font-mono text-[11px] text-muted-foreground">
                {snapshot.profile.server_url}
              </div>
            </div>
          ) : null
        }
      >
        {!snapshot || !mcpPolicy ? (
          <div className="flex h-full items-center justify-center text-sm text-muted-foreground">
            Loading workspace capabilities…
          </div>
        ) : currentRoute === "tunnels" ? (
          <TunnelsPage
            snapshot={snapshot}
            tunnels={tunnels}
            onRefresh={refreshAll}
          />
        ) : currentRoute === "inspector" ? (
          <InspectorPage inspectorPort={inspectorPort} />
        ) : currentRoute === "mcp" ? (
          <McpPage
            snapshot={snapshot}
            policy={mcpPolicy}
            onPolicyChange={setMcpPolicy}
          />
        ) : currentRoute === "profiles" ? (
          <ProfilesPage
            profiles={profiles}
            snapshot={snapshot}
            onSelectProfile={handleSelectProfile}
            onRefresh={refreshAll}
          />
        ) : currentRoute === "settings" ? (
          <SettingsPage
            snapshot={snapshot}
            inspectorPort={inspectorPort}
            onInspectorPortChange={setInspectorPort}
            theme={theme}
            onToggleTheme={toggleTheme}
          />
        ) : (
          <CloudPanelPage section={currentRoute} snapshot={snapshot} />
        )}
      </AppShell>
    </TooltipProvider>
  );
}
