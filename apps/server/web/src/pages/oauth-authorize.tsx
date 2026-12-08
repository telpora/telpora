import * as React from "react";
import { DesktopIcon, ShieldCheckIcon, TerminalWindowIcon } from "@phosphor-icons/react";
import { AlertBanner, Button, KeyValueList, TelporaMark, toast } from "@telpora/ui";
import { api, PanelApiError } from "../api";

interface OAuthAuthorizePageProps {
  baseDomain: string;
  ownerEmail: string;
  onCancel: () => void;
}

export function OAuthAuthorizePage({
  baseDomain,
  ownerEmail,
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
    <div className="flex min-h-screen items-center justify-center bg-background p-6 text-foreground">
      <div className="w-full max-w-md space-y-5 rounded-3xl border border-border bg-card p-7">
        <div className="flex flex-col items-center gap-3 text-center">
          <TelporaMark className="h-7 w-12" />
          <div className="space-y-1">
            <h1 className="text-lg font-semibold tracking-tight">
              Sign in to {clientLabel}
            </h1>
            <p className="text-xs text-muted-foreground">
              {baseDomain} · {ownerEmail}
            </p>
          </div>
        </div>

        {!valid ? (
          <AlertBanner
            variant="destructive"
            title="Invalid authorization request"
            description="Missing or malformed OAuth PKCE parameters. Start sign-in again from Telpora Desktop or CLI."
          />
        ) : (
          <>
            {error ? <AlertBanner variant="destructive" title={error} /> : null}

            <div className="flex items-center gap-3 rounded-xl border border-border/70 bg-background/60 px-3.5 py-3">
              <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-brand-accent/20 text-foreground dark:text-brand-accent">
                <Icon size={18} weight="duotone" />
              </span>
              <div className="min-w-0">
                <p className="truncate text-xs font-medium">{deviceName || clientLabel}</p>
                <p className="truncate text-[11px] text-muted-foreground">
                  Personal server access (HTTP &amp; TCP tunnels)
                </p>
              </div>
            </div>

            <div className="rounded-xl border border-border/70 bg-background/40 p-3.5">
              <KeyValueList
                items={[
                  { label: "Application", value: clientLabel },
                  ...(deviceName ? [{ label: "Device", value: deviceName }] : []),
                  { label: "Server", value: baseDomain },
                ]}
              />
            </div>

            <div className="flex items-center gap-2.5 pt-1">
              <Button variant="outline" className="flex-1" disabled={busy} onClick={onCancel}>
                Cancel
              </Button>
              <Button className="flex-1" disabled={busy} onClick={() => void handleApprove()}>
                <ShieldCheckIcon size={16} />
                {busy ? "Authorizing..." : `Authorize ${clientLabel}`}
              </Button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
