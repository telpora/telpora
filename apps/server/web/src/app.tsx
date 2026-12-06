import * as React from "react";
import type { OwnerProfile, PanelStatus } from "@telpora/shared";
import {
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
  AppShell,
  Button,
  type NavSection,
  Toaster,
  TooltipProvider,
  toast,
} from "@telpora/ui";
import { api, PanelApiError } from "./api";
import { DevicePage } from "./pages/device";
import { DomainsPage } from "./pages/domains";
import { LoginPage } from "./pages/login";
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
  | "settings";

const ROUTES: Record<RouteId, string> = {
  tunnels: "/panel/tunnels",
  subdomains: "/panel/subdomains",
  domains: "/panel/domains",
  tcp: "/panel/tcp",
  policies: "/panel/policies",
  tokens: "/panel/tokens",
  device: "/panel/device",
  settings: "/panel/settings",
};

function routeFromPath(pathname: string): RouteId {
  const clean = pathname.replace(/^\/panel\/?/, "").replace(/\/+$/, "");
  if (clean in ROUTES) return clean as RouteId;
  return "tunnels";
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

  React.useEffect(() => {
    document.documentElement.classList.toggle("dark", theme === "dark");
    window.localStorage.setItem("telpora-theme", theme);
  }, [theme]);

  React.useEffect(() => {
    const onPop = () => setRoute(routeFromPath(window.location.pathname));
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  }, []);

  React.useEffect(() => {
    let active = true;
    (async () => {
      try {
        const s = await api.status();
        if (!active) return;
        setStatus(s);
        if (s.initialized) {
          try {
            const me = await api.me();
            if (active) setOwner(me);
          } catch (err) {
            if (active && (!(err instanceof PanelApiError) || err.status !== 401)) {
              toast.error("Failed to verify session.");
            }
          }
        }
      } catch {
        if (active) toast.error("Cannot reach Telpora server API.");
      } finally {
        if (active) setBooting(false);
      }
    })();
    return () => {
      active = false;
    };
  }, []);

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
      <div className="flex h-screen items-center justify-center bg-background text-sm text-muted-foreground">
        Loading Telpora Server...
      </div>
    );
  }

  if (status && !status.initialized) {
    return (
      <TooltipProvider>
        <SetupPage
          baseDomain={baseDomain}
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
        <LoginPage baseDomain={baseDomain} onLogin={setOwner} />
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
        return <TunnelsPage />;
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
        navigation={navigation}
        theme={theme}
        onToggleTheme={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
        sidebarFooter={
          <div className="flex items-center justify-between gap-2">
            <div className="min-w-0">
              <div className="truncate text-xs font-medium text-foreground">
                {owner.email}
              </div>
              <div className="truncate font-mono text-[11px] text-muted-foreground">
                {baseDomain}
              </div>
            </div>
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="Sign out"
              onClick={() => void handleLogout()}
            >
              <SignOutIcon size={16} />
            </Button>
          </div>
        }
      >
        <div className="mx-auto max-w-5xl pt-2">{page}</div>
      </AppShell>
      <Toaster theme={theme} richColors position="bottom-right" />
    </TooltipProvider>
  );
}
