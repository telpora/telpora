import * as React from "react";
import {
  CheckCircleIcon,
  DesktopIcon,
  ShieldCheckIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";
import {
  AlertBanner,
  AuthCardShell,
  Button,
  KeyValueList,
  toast,
} from "@telpora/ui";
import { api, PanelApiError } from "../api";

interface OAuthAuthorizePageProps {
  baseDomain: string;
  ownerEmail: string;
  theme: "light" | "dark";
  onToggleTheme: () => void;
  onCancel: () => void;
}

export function OAuthAuthorizePage({
  baseDomain,
  ownerEmail,
  theme,
  onToggleTheme,
  onCancel,
}: OAuthAuthorizePageProps) {
  const params = React.useMemo(() => new URLSearchParams(window.location.search), []);
  const clientId = params.get("client_id") ?? "";
  const redirectUri = params.get("redirect_uri") ?? "";
  const codeChallenge = params.get("code_challenge") ?? "";
  const codeChallengeMethod = params.get("code_challenge_method") ?? "S256";
  const state = params.get("state");
  const deviceName = params.get("device_name");
  const [busy, setBusy] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);

  const valid =
    (clientId === "telpora-desktop" || clientId === "telpora-cli") &&
    redirectUri.startsWith("http://") &&
    codeChallenge.length >= 43;

  const clientLabel = clientId === "telpora-desktop" ? "Telpora Desktop" : "Telpora CLI";
  const Icon = clientId === "telpora-desktop" ? DesktopIcon : TerminalWindowIcon;

  const handleApprove = async () => {
    setBusy(true);
    setError(null);
    try {
      const res = await api.approveOauth({
        client_id: clientId,
        redirect_uri: redirectUri,
        code_challenge: codeChallenge,
        code_challenge_method: codeChallengeMethod,
        state,
        device_name: deviceName,
      });
      window.location.href = res.redirect_to;
    } catch (err) {
      const msg = err instanceof PanelApiError ? err.message : "Failed to authorize device.";
      setError(msg);
      toast.error(msg);
      setBusy(false);
    }
  };

  return (
    <AuthCardShell
      title={`Sign in to ${clientLabel}`}
      description={`${baseDomain} · ${ownerEmail}`}
      maxWidth="lg"
      theme={theme}
      onToggleTheme={onToggleTheme}
    >
      <div className="space-y-5">
        {!valid ? (
          <AlertBanner
            variant="destructive"
            title="Invalid authorization request"
            description="This sign-in link is incomplete or expired. Start sign-in again from Telpora Desktop or CLI."
          />
        ) : (
          <>
            {error ? <AlertBanner variant="destructive" title={error} /> : null}

            <div className="flex items-center gap-3 rounded-2xl bg-card-nested px-4 py-3.5">
              <span className="flex size-10 shrink-0 items-center justify-center rounded-xl bg-brand-accent-soft text-foreground dark:text-brand-accent">
                <Icon size={20} weight="duotone" />
              </span>
              <div className="min-w-0">
                <p className="truncate text-sm font-medium text-text-heading">
                  {deviceName || clientLabel}
                </p>
                <p className="truncate text-xs text-text-secondary">
                  Personal server access (HTTP, WS, SSE &amp; TCP tunnels)
                </p>
              </div>
            </div>

            <div className="space-y-2 rounded-2xl bg-card-nested p-4">
              <p className="text-xs font-semibold text-text-heading">
                Requested Access
              </p>
              <div className="flex items-start gap-2 text-xs text-text-secondary">
                <CheckCircleIcon size={15} weight="fill" className="mt-0.5 shrink-0 text-success" />
                <span>Open HTTP and TCP tunnels and manage reserved hostnames on {baseDomain}.</span>
              </div>
            </div>

            <KeyValueList
              variant="nested"
              items={[
                { label: "Application", value: clientLabel },
                ...(deviceName ? [{ label: "Device", value: deviceName }] : []),
                { label: "Server", value: baseDomain, mono: true },
              ]}
            />

            <div className="flex items-center gap-2.5 pt-1">
              <Button variant="outline" className="flex-1" disabled={busy} onClick={onCancel}>
                Cancel
              </Button>
              <Button className="flex-1" disabled={busy} onClick={() => void handleApprove()}>
                <ShieldCheckIcon size={16} />
                {busy ? "Authorizing…" : `Authorize ${clientLabel}`}
              </Button>
            </div>
          </>
        )}
      </div>
    </AuthCardShell>
  );
}
