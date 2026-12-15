import * as React from "react";
import type { OwnerProfile, PanelStatus } from "@telpora/shared";
import {
  ArrowClockwiseIcon,
  DevicesIcon,
  GearSixIcon,
  GlobeIcon,
  GlobeSimpleIcon,
  KeyIcon,
  NetworkIcon,
  PlugsConnectedIcon,
  ShieldCheckIcon,
  SignOutIcon,
} from "@phosphor-icons/react";
import {
  AlertBanner,
  AppShell,
  AuthCardShell,
  Badge,
  Button,
  type NavSection,
  TelporaMark,
  Toaster,
  TooltipProvider,
  toast,
} from "@telpora/ui";
import { api, PanelApiError } from "./api";
import { DevicePage } from "./pages/device";
import { DomainsPage } from "./pages/domains";
import { LoginPage } from "./pages/login";
import { OAuthAuthorizePage } from "./pages/oauth-authorize";
import { PoliciesPage } from "./pages/policies";
import { SettingsPage } from "./pages/settings";
import { SetupPage } from "./pages/setup";
import { SubdomainsPage } from "./pages/subdomains";
import { TcpPage } from "./pages/tcp";
import { TokensPage } from "./pages/tokens";
import { TunnelsPage } from "./pages/tunnels";

type RouteId =
  | "tunnels"
  | "subdomains"
  | "domains"
  | "tcp"
  | "policies"
  | "tokens"
  | "device"
  | "oauth-authorize"
  | "settings";

const ROUTES: Record<RouteId, string> = {
  tunnels: "/panel/tunnels",
  subdomains: "/panel/subdomains",
  domains: "/panel/domains",
  tcp: "/panel/tcp",
  policies: "/panel/policies",
  tokens: "/panel/tokens",
  device: "/panel/device",
  "oauth-authorize": "/panel/oauth/authorize",
  settings: "/panel/settings",
};

function routeFromPath(pathname: string): RouteId {
  const clean = pathname.replace(/^\/panel\/?/, "").replace(/\/+$/, "");
  if (clean === "oauth/authorize") return "oauth-authorize";
  if (clean in ROUTES) return clean as RouteId;
  return "tunnels";
}

function ownerInitials(email: string): string {
  const local = email.split("@")[0] ?? "O";
  return local.slice(0, 2).toUpperCase();
}

export function App() {
  const [theme, setTheme] = React.useState<"light" | "dark">(() => {
    const saved = window.localStorage.getItem("telpora-theme");
    return saved === "light" ? "light" : "dark";
  });
  const [route, setRoute] = React.useState<RouteId>(() =>
    routeFromPath(window.location.pathname),
  );
  const [status, setStatus] = React.useState<PanelStatus | null>(null);
  const [owner, setOwner] = React.useState<OwnerProfile | null>(null);
  const [booting, setBooting] = React.useState(true);
  const [retrying, setRetrying] = React.useState(false);
  const [statusError, setStatusError] = React.useState<string | null>(null);

  const toggleTheme = () => setTheme((t) => (t === "dark" ? "light" : "dark"));

  React.useEffect(() => {
    document.documentElement.classList.toggle("dark", theme === "dark");
    window.localStorage.setItem("telpora-theme", theme);
  }, [theme]);

  React.useEffect(() => {
    const onPop = () => setRoute(routeFromPath(window.location.pathname));
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  }, []);

  const loadStatus = React.useCallback(async (isRetry = false) => {
    if (isRetry) {
      setRetrying(true);
    }
    setStatusError(null);
    try {
      const s = await api.status();
      setStatus(s);
      if (s.initialized) {
        try {
          const me = await api.me();
          setOwner(me);
        } catch (err) {
          if (!(err instanceof PanelApiError) || err.status !== 401) {
            toast.error("Failed to verify session.");
          }
        }
      }
    } catch (err) {
      const message =
        err instanceof PanelApiError
          ? err.message
          : "Cannot reach Telpora server API.";
      setStatus(null);
      setStatusError(message);
      if (isRetry) {
        toast.error(message);
      }
    } finally {
      setBooting(false);
      setRetrying(false);
    }
  }, []);

  React.useEffect(() => {
    void loadStatus(false);
  }, [loadStatus]);

  const navigate = (next: RouteId) => {
    setRoute(next);
    const target = ROUTES[next];
    if (window.location.pathname !== target) {
      window.history.pushState(null, "", target);
    }
  };

  const handleLogout = async () => {
    try {
      await api.logout();
      setOwner(null);
      toast.success("Signed out.");
    } catch {
      toast.error("Failed to sign out.");
    }
  };

  const baseDomain = status?.base_domain ?? "localhost";

  if (booting) {
    return (
      <div className="flex h-screen flex-col items-center justify-center gap-4 bg-background text-foreground">
        <TelporaMark variant="full" className="size-10 animate-pulse" />
        <p className="text-xs font-medium text-text-secondary">
          Connecting to Telpora Server…
        </p>
      </div>
    );
  }

  if (!status) {
    return (
      <TooltipProvider>
        <AuthCardShell
          title="Cannot reach Telpora server"
          description={
            <>
              Start <code className="font-mono text-text-heading">telpora-server</code> on{" "}
              <code className="font-mono text-text-heading">127.0.0.1:8080</code> and retry to load the personal control panel.
            </>
          }
          badge="Offline"
          theme={theme}
          onToggleTheme={toggleTheme}
        >
          <div className="space-y-4">
            {statusError ? (
              <AlertBanner variant="destructive" title={statusError} />
            ) : null}

            <Button
              className="w-full"
              disabled={retrying}
              onClick={() => void loadStatus(true)}
            >
              <ArrowClockwiseIcon
                size={16}
                className={retrying ? "animate-spin" : undefined}
              />
              {retrying ? "Reconnecting…" : "Retry connection"}
            </Button>
          </div>
        </AuthCardShell>
        <Toaster theme={theme} richColors position="bottom-right" />
      </TooltipProvider>
    );
  }

  if (!status.initialized) {
    return (
      <TooltipProvider>
        <SetupPage
          baseDomain={baseDomain}
          theme={theme}
          onToggleTheme={toggleTheme}
          onComplete={(createdOwner) => {
            setStatus({ ...status, initialized: true });
            setOwner(createdOwner);
          }}
        />
        <Toaster theme={theme} richColors position="bottom-right" />
      </TooltipProvider>
    );
  }

  if (!owner) {
    return (
      <TooltipProvider>
        <LoginPage
          baseDomain={baseDomain}
          theme={theme}
          onToggleTheme={toggleTheme}
          onLogin={setOwner}
        />
        <Toaster theme={theme} richColors position="bottom-right" />
      </TooltipProvider>
    );
  }

  if (route === "oauth-authorize") {
    return (
      <TooltipProvider>
        <OAuthAuthorizePage
          baseDomain={baseDomain}
          ownerEmail={owner.email}
          theme={theme}
          onToggleTheme={toggleTheme}
          onCancel={() => navigate("tunnels")}
        />
        <Toaster theme={theme} richColors position="bottom-right" />
      </TooltipProvider>
    );
  }

  const navIcon = (
    Icon: React.ComponentType<{ size?: number; weight?: "regular" | "duotone" }>,
    id: RouteId,
  ) => <Icon size={18} weight={route === id ? "duotone" : "regular"} />;

  const navigation: NavSection[] = [
    {
      label: "Network",
      items: [
        {
          id: "tunnels",
          label: "Tunnels",
          icon: navIcon(PlugsConnectedIcon, "tunnels"),
          active: route === "tunnels",
          onClick: () => navigate("tunnels"),
        },
        {
          id: "subdomains",
          label: "Subdomains",
          icon: navIcon(GlobeSimpleIcon, "subdomains"),
          active: route === "subdomains",
          onClick: () => navigate("subdomains"),
        },
        {
          id: "domains",
          label: "Custom Domains",
          icon: navIcon(GlobeIcon, "domains"),
          active: route === "domains",
          onClick: () => navigate("domains"),
        },
        {
          id: "tcp",
          label: "TCP Ports",
          icon: navIcon(NetworkIcon, "tcp"),
          active: route === "tcp",
          onClick: () => navigate("tcp"),
        },
      ],
    },
    {
      label: "Security",
      items: [
        {
          id: "policies",
          label: "Policies",
          icon: navIcon(ShieldCheckIcon, "policies"),
          active: route === "policies",
          onClick: () => navigate("policies"),
        },
        {
          id: "tokens",
          label: "API Tokens",
          icon: navIcon(KeyIcon, "tokens"),
          active: route === "tokens",
          onClick: () => navigate("tokens"),
        },
        {
          id: "device",
          label: "Device Login",
          icon: navIcon(DevicesIcon, "device"),
          active: route === "device",
          onClick: () => navigate("device"),
        },
      ],
    },
    {
      label: "Server",
      items: [
        {
          id: "settings",
          label: "Settings",
          icon: navIcon(GearSixIcon, "settings"),
          active: route === "settings",
          onClick: () => navigate("settings"),
        },
      ],
    },
  ];

  const page = (() => {
    switch (route) {
      case "tunnels":
        return <TunnelsPage baseDomain={baseDomain} />;
      case "subdomains":
        return <SubdomainsPage baseDomain={baseDomain} />;
      case "domains":
        return <DomainsPage baseDomain={baseDomain} />;
      case "tcp":
        return <TcpPage baseDomain={baseDomain} />;
      case "policies":
        return <PoliciesPage baseDomain={baseDomain} />;
      case "tokens":
        return <TokensPage />;
      case "device":
        return <DevicePage />;
      case "settings":
        return (
          <SettingsPage
            onBaseDomainChanged={(next) =>
              setStatus((prev) => (prev ? { ...prev, base_domain: next } : prev))
            }
          />
        );
    }
  })();

  return (
    <TooltipProvider>
      <AppShell
        brandSlot={
          <div className="flex items-center gap-2 overflow-hidden">
            <TelporaMark />
            <div className="flex min-w-0 items-center gap-1.5">
              <span className="truncate text-[15px] font-semibold tracking-tight lowercase">
                telpora
              </span>
              <Badge variant="secondary" className="shrink-0 text-[10px] font-medium">
                Server
              </Badge>
            </div>
          </div>
        }
        navigation={navigation}
        theme={theme}
        onToggleTheme={toggleTheme}
        sidebarFooter={(collapsed) => (
          <div
            className={`flex items-center ${
              collapsed ? "justify-center" : "justify-between gap-2.5"
            }`}
          >
            <div className="flex min-w-0 items-center gap-2.5">
              <span className="flex size-8 shrink-0 items-center justify-center rounded-xl bg-brand-accent-soft text-xs font-semibold text-foreground dark:text-brand-accent">
                {ownerInitials(owner.email)}
              </span>
              {!collapsed ? (
                <div className="min-w-0">
                  <div className="truncate text-xs font-medium text-text-heading">
                    {owner.email}
                  </div>
                  <div className="truncate font-mono text-[11px] text-text-muted">
                    {baseDomain}
                  </div>
                </div>
              ) : null}
            </div>
            {!collapsed ? (
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label="Sign out"
                onClick={() => void handleLogout()}
              >
                <SignOutIcon size={16} />
              </Button>
            ) : null}
          </div>
        )}
      >
        <div className="mx-auto max-w-[1280px] space-y-6 py-1">{page}</div>
      </AppShell>
      <Toaster theme={theme} richColors position="bottom-right" />
    </TooltipProvider>
  );
}
