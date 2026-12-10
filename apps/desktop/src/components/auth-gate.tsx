import { useEffect, useState } from "react";
import {
  ArrowLeftIcon,
  ArrowRightIcon,
  CheckCircleIcon,
  CheckIcon,
  CloudIcon,
  HardDrivesIcon,
  KeyIcon,
  MoonIcon,
  SpinnerGapIcon,
  SunIcon,
  TerminalWindowIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";
import type { CliInstallStatus, ProfileSnapshot } from "@telpora/shared";
import { Button, SwitchInput, TelporaMark, TextInput, cn, toast } from "@telpora/ui";
import { ipc, type DesktopPrefs } from "../lib/ipc";
import { isMac } from "../lib/platform";
import { WindowControls } from "./window-controls";

type GateMode = "cloud" | "selfhosted" | "token" | "waiting" | "setup";

export interface AuthGateProps {
  loading: boolean;
  snapshot: ProfileSnapshot | null;
  prefs: DesktopPrefs | null;
  cliStatus: CliInstallStatus | null;
  theme: "light" | "dark";
  onToggleTheme: () => void;
  onAuthenticated: (snapshot: ProfileSnapshot) => Promise<void>;
  onFinishSetup: (crashReporting: boolean) => Promise<void>;
  onCliInstalled: (status: CliInstallStatus) => void;
}

export function AuthGate({
  loading,
  snapshot,
  prefs,
  cliStatus,
  theme,
  onToggleTheme,
  onAuthenticated,
  onFinishSetup,
  onCliInstalled,
}: AuthGateProps) {
  const needsReauth = snapshot?.auth_state === "needs_reauth";
  const isAuthenticated =
    snapshot?.auth_state === "authenticated" || snapshot?.auth_state === "offline";
  const showPostAuthSetup = isAuthenticated && prefs !== null && !prefs.onboarding_completed;

  const [mode, setMode] = useState<GateMode>(showPostAuthSetup ? "setup" : "cloud");
  const [cloudUrl, setCloudUrl] = useState("https://app.telpora.com");
  const [serverUrl, setServerUrl] = useState("");
  const [tokenServerUrl, setTokenServerUrl] = useState("");
  const [apiToken, setApiToken] = useState("");
  const [waitingTarget, setWaitingTarget] = useState<string>("Telpora Cloud");
  const [waitingServerUrl, setWaitingServerUrl] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [switchingWsId, setSwitchingWsId] = useState<string | null>(null);
  const [installingCli, setInstallingCli] = useState(false);
  const [crashReporting, setCrashReporting] = useState<boolean>(prefs?.crash_reporting ?? true);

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
      setMode("setup");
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
    setMode("waiting");
    setBusy(true);
    try {
      const nextSnap = await ipc.loginWithBrowser(targetUrl, null);
      await onAuthenticated(nextSnap);
      setBusy(false);
      // If first-time setup isn't completed, show the lightweight 1-step workspace/CLI polish screen
      if (prefs && !prefs.onboarding_completed) {
        setMode("setup");
      }
    } catch (err) {
      setBusy(false);
      const msg = err instanceof Error ? err.message : String(err);
      if (!msg.toLowerCase().includes("cancel")) {
        setError(msg);
      }
      setMode(targetUrl ? "selfhosted" : "cloud");
    }
  };

  const handleCancelWaiting = async () => {
    await ipc.cancelBrowserLogin().catch(() => {});
    setBusy(false);
    setMode(waitingServerUrl ? "selfhosted" : "cloud");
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
        setMode("setup");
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
      toast.success("Installed `telpora` CLI to PATH");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setInstallingCli(false);
    }
  };

  return (
    <div className="relative flex h-dvh w-full flex-col overflow-hidden bg-background text-foreground select-none">
      {/* Subtle ambient lime glow */}
      <div
        aria-hidden
        className="pointer-events-none absolute top-[-160px] left-1/2 h-[380px] w-[540px] -translate-x-1/2 rounded-full opacity-[0.09] blur-[110px] dark:opacity-[0.13]"
        style={{ background: "var(--brand-accent)" }}
      />

      {/* Seamless borderless draggable titlebar across macOS, Windows, and Linux */}
      <header
        data-tauri-drag-region
        className="relative z-10 flex h-11 shrink-0 items-center justify-end gap-1 px-4"
      >
        <button
          type="button"
          onClick={onToggleTheme}
          aria-label="Toggle color theme"
          className="flex size-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
        >
          {theme === "dark" ? <SunIcon size={15} /> : <MoonIcon size={15} />}
        </button>
        {!isMac ? <WindowControls /> : null}
      </header>

      {/* Main centered composition */}
      <div className="relative z-10 flex flex-1 items-center justify-center px-6 pb-10">
        {loading ? (
          <div className="flex flex-col items-center gap-4">
            <div className="flex size-12 items-center justify-center rounded-2xl border border-border/60 bg-card shadow-sm">
              <TelporaMark className="size-6" />
            </div>
            <div className="flex items-center gap-2 text-xs text-muted-foreground">
              <SpinnerGapIcon size={14} className="animate-spin" />
              <span>Starting Telpora…</span>
            </div>
          </div>
        ) : mode === "waiting" ? (
          <div className="telpora-view-enter w-full max-w-[380px] text-center">
            <div className="mx-auto mb-5 flex size-12 items-center justify-center rounded-2xl border border-border/60 bg-card shadow-sm">
              <SpinnerGapIcon size={22} className="animate-spin text-foreground dark:text-brand-accent" />
            </div>
            <h1 className="text-[19px] font-semibold tracking-tight text-foreground">
              Waiting for browser sign-in
            </h1>
            <p className="mt-2 text-[13px] leading-relaxed text-muted-foreground">
              Approve access to <span className="font-medium text-foreground">{waitingTarget}</span>{" "}
              in your browser. Telpora will return automatically.
            </p>
            <div className="mt-7 flex items-center justify-center gap-2.5">
              <Button
                variant="outline"
                size="sm"
                onClick={() => void startBrowserSignIn(waitingServerUrl, waitingTarget)}
              >
                Open again
              </Button>
              <Button variant="ghost" size="sm" onClick={() => void handleCancelWaiting()}>
                Cancel
              </Button>
            </div>
          </div>
        ) : mode === "setup" && snapshot ? (
          <div className="telpora-view-enter w-full max-w-[420px]">
            <div className="mb-6 flex items-center gap-3">
              <div className="flex size-10 items-center justify-center rounded-xl border border-border/60 bg-card">
                <CheckCircleIcon size={20} weight="duotone" className="text-success" />
              </div>
              <div className="min-w-0">
                <h1 className="truncate text-[18px] font-semibold tracking-tight">
                  You’re signed in
                </h1>
                <p className="truncate text-xs text-muted-foreground">
                  {snapshot.whoami?.email ?? snapshot.profile.server_url}
                </p>
              </div>
            </div>

            {snapshot.profile.edition === "cloud" && (snapshot.workspaces?.length ?? 0) > 1 ? (
              <div className="mb-5">
                <p className="mb-2 text-[11px] font-medium tracking-wider text-muted-foreground uppercase">
                  Choose workspace
                </p>
                <div className="divide-y divide-border/50 overflow-hidden rounded-xl border border-border/60 bg-card">
                  {(snapshot.workspaces ?? []).map((ws) => {
                    const selected =
                      snapshot.active_workspace?.id === ws.id ||
                      snapshot.profile.workspace_id === ws.id;
                    return (
                      <button
                        key={ws.id}
                        type="button"
                        disabled={switchingWsId === ws.id}
                        onClick={() => void handleSwitchWorkspace(ws.id)}
                        className="flex w-full items-center justify-between px-3.5 py-2.5 text-left transition-colors hover:bg-foreground/[0.03]"
                      >
                        <div className="min-w-0">
                          <div className="truncate text-[13px] font-medium text-foreground">
                            {ws.name}
                          </div>
                          <div className="truncate text-[11px] text-muted-foreground">
                            {ws.slug} · {ws.plan}
                          </div>
                        </div>
                        {selected ? (
                          <CheckIcon size={15} weight="bold" className="shrink-0 text-foreground dark:text-brand-accent" />
                        ) : null}
                      </button>
                    );
                  })}
                </div>
              </div>
            ) : null}

            {cliStatus && cliStatus.state === "not_installed" ? (
              <div className="mb-6 flex items-center justify-between gap-3 rounded-xl border border-border/60 bg-card px-3.5 py-3">
                <div className="flex min-w-0 items-center gap-2.5">
                  <TerminalWindowIcon size={17} className="shrink-0 text-muted-foreground" />
                  <div className="min-w-0">
                    <div className="text-[13px] font-medium">Install `telpora` CLI</div>
                    <div className="truncate text-[11px] text-muted-foreground">
                      Use tunnels and stacks from your terminal
                    </div>
                  </div>
                </div>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void handleInstallCli()}
                  disabled={installingCli}
                >
                  {installingCli ? "Installing…" : "Install"}
                </Button>
              </div>
            ) : null}

            <div className="mb-6 flex items-center justify-between gap-3 rounded-xl border border-border/60 bg-card px-3.5 py-3">
              <div className="min-w-0">
                <div className="text-[13px] font-medium">Anonymous crash reports</div>
                <div className="text-[11px] text-muted-foreground">
                  Send crash &amp; error diagnostics (tokens scrubbed) to help stabilize Telpora
                </div>
              </div>
              <SwitchInput
                label=""
                checked={crashReporting}
                onChange={setCrashReporting}
              />
            </div>

            <Button
              className="w-full"
              size="lg"
              onClick={() => void onFinishSetup(crashReporting)}
            >
              Open Workbench
              <ArrowRightIcon size={15} className="ml-1.5" />
            </Button>
          </div>
        ) : (
          <div className="telpora-view-enter w-full max-w-[392px]">
            {/* Brand + Title */}
            <div className="mb-7 flex flex-col items-center text-center">
              <div className="mb-4 flex size-12 items-center justify-center rounded-2xl border border-border/60 bg-card shadow-sm">
                <TelporaMark className="size-6" />
              </div>
              <h1 className="text-[22px] font-semibold tracking-tight text-foreground">
                {mode === "selfhosted"
                  ? "Connect self-hosted server"
                  : mode === "token"
                    ? "Connect with API token"
                    : needsReauth
                      ? "Sign in again"
                      : "Sign in to Telpora"}
              </h1>
              <p className="mt-1.5 max-w-[320px] text-[13px] leading-relaxed text-muted-foreground">
                {mode === "selfhosted"
                  ? "Enter your Telpora server URL. Edition and login method are detected automatically."
                  : mode === "token"
                    ? "Paste an API token from your Telpora account or self-hosted panel."
                    : needsReauth
                      ? "Your session expired or was revoked. Re-authenticate to resume tunnels."
                      : "Share local ports, inspect webhooks, and switch workspaces from one place."}
              </p>
            </div>

            {error ? (
              <div className="mb-4 flex items-start gap-2 rounded-xl border border-destructive/30 bg-destructive/10 px-3 py-2.5 text-xs text-destructive">
                <WarningCircleIcon size={15} className="mt-0.5 shrink-0" />
                <span className="selectable leading-relaxed">{error}</span>
              </div>
            ) : null}

            {mode === "cloud" ? (
              <div className="space-y-3">
                <button
                  type="button"
                  disabled={busy}
                  onClick={() =>
                    void startBrowserSignIn(
                      needsReauth && snapshot?.profile.edition === "server"
                        ? snapshot.profile.server_url
                        : null,
                      needsReauth && snapshot?.profile.edition === "server"
                        ? snapshot.profile.server_url
                        : "Telpora Cloud",
                    )
                  }
                  className={cn(
                    "flex h-11 w-full items-center justify-center gap-2 rounded-xl bg-brand-accent px-4 text-[13.5px] font-semibold text-brand-accent-foreground shadow-sm transition-all hover:brightness-95 active:scale-[0.99] disabled:opacity-50",
                  )}
                >
                  <CloudIcon size={17} weight="duotone" />
                  <span>
                    {needsReauth && snapshot?.profile.edition === "server"
                      ? `Sign in to ${snapshot.profile.name}`
                      : "Continue with Telpora Cloud"}
                  </span>
                  <ArrowRightIcon size={14} weight="bold" />
                </button>

                <div className="relative py-2">
                  <div className="absolute inset-0 flex items-center">
                    <div className="w-full border-t border-border/50" />
                  </div>
                  <div className="relative flex justify-center">
                    <span className="bg-background px-2.5 text-[11px] text-muted-foreground/70">
                      or
                    </span>
                  </div>
                </div>

                <Button
                  variant="outline"
                  className="h-10 w-full justify-center gap-2 rounded-xl text-[13px]"
                  onClick={() => {
                    setError(null);
                    setMode("selfhosted");
                  }}
                >
                  <HardDrivesIcon size={15} />
                  Connect a self-hosted server
                </Button>

                <div className="pt-3 text-center">
                  <button
                    type="button"
                    onClick={() => {
                      setError(null);
                      setMode("token");
                    }}
                    className="inline-flex items-center gap-1.5 text-[12px] text-muted-foreground transition-colors hover:text-foreground"
                  >
                    <KeyIcon size={13} />
                    <span>Use an API token</span>
                  </button>
                </div>
              </div>
            ) : mode === "selfhosted" ? (
              <form
                className="space-y-3"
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
                <Button type="submit" className="h-10 w-full rounded-xl" disabled={busy}>
                  Continue in browser
                  <ArrowRightIcon size={14} className="ml-1.5" />
                </Button>
                <div className="pt-2 text-center">
                  <button
                    type="button"
                    onClick={() => {
                      setError(null);
                      setMode("cloud");
                    }}
                    className="inline-flex items-center gap-1.5 text-[12px] text-muted-foreground transition-colors hover:text-foreground"
                  >
                    <ArrowLeftIcon size={13} />
                    <span>Back to Telpora Cloud</span>
                  </button>
                </div>
              </form>
            ) : (
              <form className="space-y-3" onSubmit={(e) => void handleTokenConnect(e)}>
                <TextInput
                  label="Server URL"
                  placeholder={cloudUrl}
                  hint="Leave empty for Telpora Cloud"
                  value={tokenServerUrl}
                  onChange={setTokenServerUrl}
                />
                <TextInput
                  label="API Token"
                  type="password"
                  placeholder="tlp_usr_… or tlp_srv_…"
                  value={apiToken}
                  onChange={setApiToken}
                  autoFocus
                />
                <Button type="submit" className="h-10 w-full rounded-xl" disabled={busy}>
                  {busy ? "Verifying…" : "Connect"}
                </Button>
                <div className="pt-2 text-center">
                  <button
                    type="button"
                    onClick={() => {
                      setError(null);
                      setMode("cloud");
                    }}
                    className="inline-flex items-center gap-1.5 text-[12px] text-muted-foreground transition-colors hover:text-foreground"
                  >
                    <ArrowLeftIcon size={13} />
                    <span>Back to browser sign-in</span>
                  </button>
                </div>
              </form>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
