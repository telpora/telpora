import { useEffect, useState } from "react";
import {
  ArrowRightIcon,
  CheckIcon,
  CloudIcon,
  HardDrivesIcon,
  KeyIcon,
  MoonIcon,
  SpinnerGapIcon,
  SunIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";
import type { CliInstallStatus, ProfileRecord, ProfileSnapshot } from "@telpora/shared";
import {
  AlertBanner,
  AuthCardShell,
  Badge,
  Button,
  PasswordInput,
  ResourceList,
  ResourceRow,
  SectionCard,
  SegmentedControl,
  SettingRow,
  StepList,
  Switch,
  TelporaMark,
  TextInput,
  toast,
} from "@telpora/ui";
import { ipc, type DesktopPrefs } from "../lib/ipc";
import { isMac } from "../lib/platform";
import { WindowControls } from "./window-controls";

type ConnectMethod = "cloud" | "selfhosted" | "token";
type GateStage = "connect" | "waiting" | "setup";

export interface AuthGateProps {
  loading: boolean;
  profiles?: ProfileRecord[];
  snapshot: ProfileSnapshot | null;
  prefs: DesktopPrefs | null;
  cliStatus: CliInstallStatus | null;
  theme: "light" | "dark";
  onToggleTheme: () => void;
  onAuthenticated: (snapshot: ProfileSnapshot) => Promise<void>;
  onSwitchProfile?: (profileName: string) => Promise<void>;
  onFinishSetup: (crashReporting: boolean) => Promise<void>;
  onCliInstalled: (status: CliInstallStatus) => void;
}

export function AuthGate({
  loading,
  profiles = [],
  snapshot,
  prefs,
  cliStatus,
  theme,
  onToggleTheme,
  onAuthenticated,
  onSwitchProfile,
  onFinishSetup,
  onCliInstalled,
}: AuthGateProps) {
  const needsReauth = snapshot?.auth_state === "needs_reauth";
  const isAuthenticated =
    snapshot?.auth_state === "authenticated" || snapshot?.auth_state === "offline";
  const showPostAuthSetup = isAuthenticated && prefs !== null && !prefs.onboarding_completed;

  const [stage, setStage] = useState<GateStage>(showPostAuthSetup ? "setup" : "connect");
  const [method, setMethod] = useState<ConnectMethod>(
    needsReauth && snapshot?.profile.edition === "server" ? "selfhosted" : "cloud",
  );
  const [cloudUrl, setCloudUrl] = useState("https://app.telpora.com");
  const [serverUrl, setServerUrl] = useState(
    needsReauth && snapshot?.profile.edition === "server" ? snapshot.profile.server_url : "",
  );
  const [tokenServerUrl, setTokenServerUrl] = useState("");
  const [apiToken, setApiToken] = useState("");
  const [waitingTarget, setWaitingTarget] = useState<string>("Telpora Cloud");
  const [waitingServerUrl, setWaitingServerUrl] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [switchingWsId, setSwitchingWsId] = useState<string | null>(null);
  const [installingCli, setInstallingCli] = useState(false);
  const [crashReporting, setCrashReporting] = useState<boolean>(prefs?.crash_reporting ?? true);

  const otherProfiles = profiles.filter((p) => p.name !== snapshot?.profile.name);

  useEffect(() => {
    void ipc
      .getDefaultCloudUrl()
      .then((u) => {
        if (u) setCloudUrl(u);
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (showPostAuthSetup) {
      setStage("setup");
    }
  }, [showPostAuthSetup]);

  useEffect(() => {
    if (prefs) {
      setCrashReporting(prefs.crash_reporting);
    }
  }, [prefs]);

  const startBrowserSignIn = async (targetUrl: string | null, label: string) => {
    setError(null);
    setWaitingTarget(label);
    setWaitingServerUrl(targetUrl);
    setStage("waiting");
    setBusy(true);
    try {
      const nextSnap = await ipc.loginWithBrowser(targetUrl, null);
      await onAuthenticated(nextSnap);
      setBusy(false);
      if (prefs && !prefs.onboarding_completed) {
        setStage("setup");
      }
    } catch (err) {
      setBusy(false);
      const msg = err instanceof Error ? err.message : String(err);
      if (!msg.toLowerCase().includes("cancel")) {
        setError(msg);
      }
      setStage("connect");
    }
  };

  const handleCancelWaiting = async () => {
    await ipc.cancelBrowserLogin().catch(() => {});
    setBusy(false);
    setStage("connect");
  };

  const handleTokenConnect = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!apiToken.trim()) {
      setError("Paste an API token to continue.");
      return;
    }
    setError(null);
    setBusy(true);
    try {
      const nextSnap = await ipc.connectWithToken(
        tokenServerUrl.trim() || null,
        apiToken.trim(),
        null,
      );
      setApiToken("");
      await onAuthenticated(nextSnap);
      if (prefs && !prefs.onboarding_completed) {
        setStage("setup");
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSwitchWorkspace = async (workspaceId: string) => {
    setSwitchingWsId(workspaceId);
    try {
      const nextSnap = await ipc.switchWorkspace(workspaceId, snapshot?.profile.name ?? null);
      await onAuthenticated(nextSnap);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setSwitchingWsId(null);
    }
  };

  const handleInstallCli = async () => {
    setInstallingCli(true);
    try {
      const next = await ipc.installCliToPath();
      onCliInstalled(next);
      toast.success("Installed telpora CLI to PATH");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setInstallingCli(false);
    }
  };

  const desktopHeader = (
    <header
      data-tauri-drag-region
      className="relative z-20 flex h-11 shrink-0 items-center justify-end gap-1 px-4 select-none"
    >
      <button
        type="button"
        onClick={onToggleTheme}
        aria-label="Toggle color theme"
        title={theme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
        className="flex size-7 items-center justify-center rounded-lg text-text-secondary transition-colors hover:bg-surface-hover hover:text-foreground"
      >
        {theme === "dark" ? <SunIcon size={15} /> : <MoonIcon size={15} />}
      </button>
      {!isMac ? <WindowControls /> : null}
    </header>
  );

  if (loading) {
    return (
      <div className="relative flex h-dvh w-full flex-col overflow-hidden bg-background text-foreground select-none">
        {desktopHeader}
        <div className="flex flex-1 flex-col items-center justify-center gap-4 pb-10">
          <div className="flex size-12 items-center justify-center rounded-2xl bg-card">
            <TelporaMark className="size-6" />
          </div>
          <div className="flex items-center gap-2 text-xs text-text-secondary">
            <SpinnerGapIcon size={14} className="animate-spin" />
            <span>Starting Telpora…</span>
          </div>
        </div>
      </div>
    );
  }

  if (stage === "waiting") {
    return (
      <AuthCardShell
        desktopHeader={desktopHeader}
        maxWidth="sm"
        title="Waiting for browser sign-in"
        description={
          <>
            Approve access to{" "}
            <span className="font-medium text-text-heading">{waitingTarget}</span> in your
            browser. Telpora will return automatically.
          </>
        }
      >
        <div className="flex flex-col items-center gap-5 py-2 text-center">
          <div className="flex size-12 items-center justify-center rounded-2xl bg-card-nested">
            <SpinnerGapIcon
              size={22}
              className="animate-spin text-foreground dark:text-brand-accent"
            />
          </div>

          <StepList
            className="w-full text-left"
            steps={[
              {
                label: "Browser authorization opened",
                description: waitingTarget,
                status: "done",
              },
              {
                label: "Confirm access in your browser",
                description: "Waiting for you to finish signing in…",
                status: "current",
              },
              {
                label: "Open Workbench",
                status: "pending",
              },
            ]}
          />

          <div className="flex w-full items-center gap-2 pt-1">
            <Button
              variant="outline"
              size="sm"
              className="flex-1"
              onClick={() => void startBrowserSignIn(waitingServerUrl, waitingTarget)}
            >
              Open again
            </Button>
            <Button
              variant="ghost"
              size="sm"
              className="flex-1"
              onClick={() => void handleCancelWaiting()}
            >
              Cancel
            </Button>
          </div>
        </div>
      </AuthCardShell>
    );
  }

  if (stage === "setup" && snapshot) {
    const cliInstalled = cliStatus?.state === "installed";
    const showCliRow = cliStatus && cliStatus.state !== "bundled_missing" && cliStatus.state !== "standalone_detected";
    const multipleWorkspaces =
      snapshot.profile.edition === "cloud" && (snapshot.workspaces?.length ?? 0) > 1;

    return (
      <AuthCardShell
        desktopHeader={desktopHeader}
        maxWidth="lg"
        badge="Connected"
        title="Finish setting up Workbench"
        description={snapshot.whoami?.email ?? snapshot.profile.server_url}
        cardClassName="p-0 overflow-hidden"
      >
        <div className="divide-y divide-border-subtle">
          <div className="p-5">
            <StepList
              steps={[
                {
                  label: "Account connected",
                  description:
                    snapshot.profile.edition === "cloud"
                      ? `Signed in to Telpora Cloud`
                      : `Connected to ${snapshot.profile.server_url}`,
                  status: "done",
                },
                ...(multipleWorkspaces
                  ? [
                      {
                        label: "Select default workspace",
                        description: snapshot.active_workspace?.name ?? "Choose below",
                        status: "done" as const,
                      },
                    ]
                  : []),
                {
                  label: "Configure optional local tools",
                  description: "You can change these anytime in Settings.",
                  status: "current",
                },
              ]}
            />
          </div>

          {multipleWorkspaces ? (
            <div className="p-5">
              <p className="mb-2.5 text-[11px] font-semibold tracking-wider text-text-hint uppercase">
                Active Workspace
              </p>
              <SectionCard flush className="bg-card-nested">
                <ResourceList contained={false}>
                  {(snapshot.workspaces ?? []).map((ws) => {
                    const selected =
                      snapshot.active_workspace?.id === ws.id ||
                      snapshot.profile.workspace_id === ws.id;
                    return (
                      <ResourceRow
                        key={ws.id}
                        active={selected}
                        onClick={() => {
                          if (switchingWsId !== ws.id) {
                            void handleSwitchWorkspace(ws.id);
                          }
                        }}
                        title={ws.name}
                        subtitle={`${ws.slug} · ${ws.plan}`}
                        actions={
                          selected ? (
                            <CheckIcon
                              size={15}
                              weight="bold"
                              className="text-foreground dark:text-brand-accent"
                            />
                          ) : null
                        }
                      />
                    );
                  })}
                </ResourceList>
              </SectionCard>
            </div>
          ) : null}

          {showCliRow ? (
            <SettingRow
              title={
                <span className="inline-flex items-center gap-2">
                  <TerminalWindowIcon size={15} className="text-text-muted" />
                  <span>
                    Install <code className="font-mono text-xs">telpora</code> CLI
                  </span>
                </span>
              }
              description={
                cliInstalled
                  ? `Installed at ${cliStatus.link_path}`
                  : "Use Telpora from your terminal alongside the desktop app."
              }
              badge={cliInstalled ? <Badge variant="secondary">Installed</Badge> : undefined}
              control={
                cliInstalled ? null : (
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() => void handleInstallCli()}
                    disabled={installingCli}
                  >
                    {installingCli ? "Installing…" : "Install"}
                  </Button>
                )
              }
            />
          ) : null}

          <SettingRow
            title="Anonymous crash reports"
            description="Send anonymous crash reports to help improve Telpora. Secrets are never included."
            control={
              <Switch
                checked={crashReporting}
                onCheckedChange={setCrashReporting}
                aria-label="Anonymous crash reports"
              />
            }
          />

          <div className="p-5">
            <Button
              className="w-full"
              size="lg"
              onClick={() => void onFinishSetup(crashReporting)}
            >
              Open Workbench
              <ArrowRightIcon size={15} />
            </Button>
          </div>
        </div>
      </AuthCardShell>
    );
  }

  return (
    <AuthCardShell
      desktopHeader={desktopHeader}
      maxWidth="md"
      badge={needsReauth ? "Session Expired" : undefined}
      title={needsReauth ? "Sign in again" : "Sign in to Telpora"}
      description={
        needsReauth
          ? `Your session for ${snapshot?.profile.edition === "cloud" ? "Telpora Cloud" : snapshot?.profile.name} expired or was revoked. Re-authenticate to resume tunnels.`
          : "Expose local ports, inspect webhooks, and orchestrate project stacks."
      }
      topBanner={
        needsReauth && otherProfiles.length > 0 && onSwitchProfile ? (
          <AlertBanner
            variant="info"
            title="Switch to another saved connection"
            description="You have other profiles already configured on this device."
            action={
              <Button
                size="xs"
                variant="outline"
                onClick={() => void onSwitchProfile(otherProfiles[0].name)}
              >
                Switch to{" "}
                {otherProfiles[0].edition === "cloud"
                  ? "Telpora Cloud"
                  : otherProfiles[0].name}
              </Button>
            }
          />
        ) : undefined
      }
    >
      <div className="space-y-5">
        <SegmentedControl<ConnectMethod>
          fullWidth
          ariaLabel="Connection method"
          value={method}
          onValueChange={(next) => {
            setError(null);
            setMethod(next);
          }}
          options={[
            {
              value: "cloud",
              label: "Cloud",
              icon: <CloudIcon weight={method === "cloud" ? "duotone" : "regular"} />,
            },
            {
              value: "selfhosted",
              label: "Self-Hosted",
              icon: <HardDrivesIcon weight={method === "selfhosted" ? "duotone" : "regular"} />,
            },
            {
              value: "token",
              label: "API Token",
              icon: <KeyIcon weight={method === "token" ? "duotone" : "regular"} />,
            },
          ]}
        />

        {error ? (
          <AlertBanner variant="destructive" title={error} />
        ) : null}

        {method === "cloud" ? (
          <div className="space-y-4">
            <div className="rounded-xl bg-card-nested p-4 text-xs leading-relaxed text-text-secondary">
              Sign in with your browser to sync workspaces, subdomains, and team presets.
            </div>

            <button
              type="button"
              disabled={busy}
              onClick={() => void startBrowserSignIn(null, "Telpora Cloud")}
              className="flex h-11 w-full items-center justify-center gap-2 rounded-xl bg-brand-accent px-4 text-[13.5px] font-semibold text-brand-accent-foreground transition-all hover:brightness-95 active:scale-[0.99] disabled:opacity-50"
            >
              <CloudIcon size={17} weight="duotone" />
              <span>Continue with Telpora Cloud</span>
              <ArrowRightIcon size={14} weight="bold" />
            </button>
          </div>
        ) : method === "selfhosted" ? (
          <form
            className="space-y-4"
            onSubmit={(e) => {
              e.preventDefault();
              const trimmed = serverUrl.trim();
              if (!trimmed) {
                setError("Enter your server URL (e.g. https://tunnel.example.com).");
                return;
              }
              const normalized =
                trimmed.startsWith("http://") || trimmed.startsWith("https://")
                  ? trimmed
                  : `https://${trimmed}`;
              void startBrowserSignIn(normalized, normalized);
            }}
          >
            <TextInput
              label="Server URL"
              placeholder="https://tunnel.company.com"
              value={serverUrl}
              onChange={setServerUrl}
              autoFocus
            />
            <Button type="submit" size="lg" className="w-full" disabled={busy}>
              Continue in browser
              <ArrowRightIcon size={14} />
            </Button>
          </form>
        ) : (
          <form className="space-y-4" onSubmit={(e) => void handleTokenConnect(e)}>
            <TextInput
              label="Server URL"
              optional
              placeholder={cloudUrl}
              hint="Leave empty for Telpora Cloud."
              value={tokenServerUrl}
              onChange={setTokenServerUrl}
            />
            <PasswordInput
              label="API Token"
              placeholder="Paste your API token"
              value={apiToken}
              onChange={setApiToken}
              autoFocus
            />
            <Button type="submit" size="lg" className="w-full" disabled={busy}>
              {busy ? "Verifying…" : "Connect"}
            </Button>
          </form>
        )}
      </div>
    </AuthCardShell>
  );
}
