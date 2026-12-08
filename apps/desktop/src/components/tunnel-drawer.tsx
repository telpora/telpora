import { useEffect, useState } from "react";
import {
  FolderOpenIcon,
  GlobeIcon,
  PlugsConnectedIcon,
  PlusIcon,
  ShieldIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { Edition, ManagedTunnel } from "@telpora/shared";
import {
  Button,
  CidrInput,
  Sheet,
  SwitchInput,
  TextInput,
  cn,
  toast,
} from "@telpora/ui";
import { ipc, pickFolderDialog } from "../lib/ipc";
import { isWindows } from "../lib/platform";

export interface TunnelDrawerProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initialMode?: "http" | "static" | "tcp";
  initialTarget?: string;
  edition: Edition;
  activeProfileName?: string | null;
  onStarted: (tunnel: ManagedTunnel) => void;
}

type DrawerTab = "basics" | "routing" | "policies";

export function TunnelDrawer({
  open,
  onOpenChange,
  initialMode = "http",
  initialTarget = "3000",
  edition,
  activeProfileName,
  onStarted,
}: TunnelDrawerProps) {
  const [mode, setMode] = useState<"http" | "static" | "tcp">(initialMode);
  const [tab, setTab] = useState<DrawerTab>("basics");
  const [target, setTarget] = useState(initialTarget);
  const [name, setName] = useState("");
  const [subdomain, setSubdomain] = useState("");
  const [domain, setDomain] = useState("");
  const [remotePort, setRemotePort] = useState("");
  const [spa, setSpa] = useState(true);
  const [dirListing, setDirListing] = useState(false);

  // Routing & Headers
  const [hostHeader, setHostHeader] = useState("");
  const [routes, setRoutes] = useState<string[]>([]);
  const [requestHeaders, setRequestHeaders] = useState<string[]>([]);
  const [responseHeaders, setResponseHeaders] = useState<string[]>([]);
  const [preventCors, setPreventCors] = useState(false);
  const [noVite, setNoVite] = useState(false);

  // Policies
  const [allowCidrs, setAllowCidrs] = useState<string[]>([]);
  const [denyCidrs, setDenyCidrs] = useState<string[]>([]);
  const [basicAuth, setBasicAuth] = useState("");
  const [bearerToken, setBearerToken] = useState("");
  const [rateLimitRpm, setRateLimitRpm] = useState("");
  const [emailAuth, setEmailAuth] = useState("");
  const [verifyWebhook, setVerifyWebhook] = useState("");

  const [starting, setStarting] = useState(false);

  useEffect(() => {
    if (open) {
      setMode(initialMode);
      setTarget(initialTarget);
      setTab("basics");
    }
  }, [open, initialMode, initialTarget]);

  const handleBrowseFolder = async () => {
    const picked = await pickFolderDialog("Select static folder to share");
    if (picked) {
      setMode("static");
      setTarget(picked);
    }
  };

  const handleSubmit = async () => {
    const cleanTarget = target.trim();
    if (!cleanTarget) {
      toast.error(mode === "static" ? "Choose a folder path." : "Enter a local port or host:port.");
      return;
    }
    setStarting(true);
    try {
      const policy = {
        allow_cidrs: allowCidrs,
        deny_cidrs: denyCidrs,
        basic_auth: basicAuth.trim() || null,
        bearer_token: bearerToken.trim() || null,
        rate_limit_rpm: rateLimitRpm.trim() ? Number(rateLimitRpm.trim()) : null,
        email_auth:
          edition === "cloud" && emailAuth.trim()
            ? emailAuth
                .split(",")
                .map((s) => s.trim())
                .filter(Boolean)
            : [],
        verify_webhook: edition === "cloud" ? verifyWebhook.trim() || null : null,
      };

      let tunnel: ManagedTunnel;
      if (mode === "tcp") {
        tunnel = await ipc.startTcpTunnel({
          profile: activeProfileName ?? null,
          name: name.trim() || null,
          target: cleanTarget,
          remote_port: remotePort.trim() ? Number(remotePort.trim()) : null,
          allow_cidrs: allowCidrs,
          deny_cidrs: denyCidrs,
        });
      } else if (mode === "static") {
        tunnel = await ipc.startStaticFolderTunnel({
          profile: activeProfileName ?? null,
          name: name.trim() || null,
          folder_path: cleanTarget,
          subdomain: subdomain.trim() || null,
          domain: domain.trim() || null,
          spa,
          dir_listing: dirListing,
          prevent_cors: preventCors,
        });
      } else {
        tunnel = await ipc.startHttpTunnel({
          profile: activeProfileName ?? null,
          name: name.trim() || null,
          target: cleanTarget,
          subdomain: subdomain.trim() || null,
          domain: domain.trim() || null,
          host_header: hostHeader.trim() || null,
          routes: routes.map((r) => r.trim()).filter(Boolean),
          request_headers: requestHeaders.map((h) => h.trim()).filter(Boolean),
          response_headers: responseHeaders.map((h) => h.trim()).filter(Boolean),
          prevent_cors: preventCors,
          no_vite: noVite,
          policy,
        });
      }

      toast.success(`Tunnel started: ${tunnel.public_urls[0] ?? tunnel.name}`);
      onStarted(tunnel);
      onOpenChange(false);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setStarting(false);
    }
  };

  return (
    <Sheet
      open={open}
      onOpenChange={onOpenChange}
      size="lg"
      title="New Tunnel"
      description="Expose a local HTTP service, static directory, or raw TCP port."
      footer={
        <div className="flex w-full items-center justify-end gap-2">
          <Button variant="ghost" size="sm" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button size="sm" disabled={starting} onClick={() => void handleSubmit()}>
            {starting ? "Starting…" : "Start Tunnel"}
          </Button>
        </div>
      }
    >
      <div className="space-y-5 pb-6">
        {/* Mode Switcher */}
        <div className="grid grid-cols-3 gap-1 rounded-xl border border-border/60 bg-muted/40 p-1">
          {(
            [
              { id: "http", label: "HTTP", icon: GlobeIcon },
              { id: "static", label: "Static Folder", icon: FolderOpenIcon },
              { id: "tcp", label: "TCP", icon: PlugsConnectedIcon },
            ] as const
          ).map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              onClick={() => {
                setMode(id);
                if (id === "tcp" && tab === "routing") setTab("basics");
              }}
              className={cn(
                "flex items-center justify-center gap-1.5 rounded-lg py-1.5 text-xs font-medium transition-colors",
                mode === id
                  ? "bg-background text-foreground shadow-xs"
                  : "text-muted-foreground hover:text-foreground",
              )}
            >
              <Icon size={14} weight={mode === id ? "duotone" : "regular"} />
              <span>{label}</span>
            </button>
          ))}
        </div>

        {/* Section Tabs */}
        <div className="flex items-center gap-1 border-b border-border/50 pb-2">
          {(
            [
              { id: "basics", label: "Basics" },
              ...(mode !== "tcp" ? [{ id: "routing" as const, label: "Routing & Headers" }] : []),
              { id: "policies", label: "Access Policies" },
            ] as const
          ).map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={() => setTab(item.id)}
              className={cn(
                "rounded-md px-2.5 py-1 text-xs font-medium transition-colors",
                tab === item.id
                  ? "bg-foreground/[0.08] text-foreground"
                  : "text-muted-foreground hover:text-foreground",
              )}
            >
              {item.label}
            </button>
          ))}
        </div>

        {tab === "basics" ? (
          <div className="space-y-4">
            {mode === "static" ? (
              <div className="space-y-2">
                <TextInput
                  label="Folder Path"
                  placeholder={isWindows ? "C:\\path\\to\\dist" : "/path/to/dist"}
                  value={target}
                  onChange={setTarget}
                />
                <Button variant="outline" size="sm" onClick={() => void handleBrowseFolder()}>
                  <FolderOpenIcon size={14} className="mr-1.5" />
                  Choose Folder…
                </Button>
              </div>
            ) : (
              <TextInput
                label={mode === "tcp" ? "Local TCP Target" : "Local Target"}
                placeholder={mode === "tcp" ? "5432 or 127.0.0.1:5432" : "3000 or http://localhost:8000"}
                value={target}
                onChange={setTarget}
                autoFocus
              />
            )}

            <TextInput
              label="Label"
              placeholder="Optional display name (e.g. api-dev)"
              value={name}
              onChange={setName}
            />

            {mode === "tcp" ? (
              <TextInput
                label="Remote Port"
                placeholder="Auto-assigned if blank"
                value={remotePort}
                onChange={setRemotePort}
              />
            ) : (
              <div className="grid grid-cols-2 gap-3">
                <TextInput
                  label="Subdomain"
                  placeholder="Optional (e.g. demo)"
                  value={subdomain}
                  onChange={setSubdomain}
                />
                <TextInput
                  label="Custom Domain"
                  placeholder="Optional (e.g. app.acme.dev)"
                  value={domain}
                  onChange={setDomain}
                />
              </div>
            )}

            {mode === "static" ? (
              <div className="space-y-2 pt-1">
                <SwitchInput
                  label="Single-Page App Fallback"
                  hint="Serve index.html for unknown routes"
                  checked={spa}
                  onChange={setSpa}
                />
                <SwitchInput
                  label="Directory Listing"
                  hint="Allow browsing files when no index.html is present"
                  checked={dirListing}
                  onChange={setDirListing}
                />
              </div>
            ) : null}
          </div>
        ) : tab === "routing" ? (
          <div className="space-y-4">
            {mode === "http" ? (
              <>
                <TextInput
                  label="Host Header Override"
                  placeholder="rewrite or custom.local"
                  value={hostHeader}
                  onChange={setHostHeader}
                />
                <StringListField
                  label="Path Prefix Routes"
                  placeholder="/api=127.0.0.1:8080"
                  items={routes}
                  onChange={setRoutes}
                />
                <StringListField
                  label="Request Headers"
                  placeholder="X-Forwarded-Env: staging"
                  items={requestHeaders}
                  onChange={setRequestHeaders}
                />
                <StringListField
                  label="Response Headers"
                  placeholder="X-Robots-Tag: noindex"
                  items={responseHeaders}
                  onChange={setResponseHeaders}
                />
                <SwitchInput
                  label="Disable Vite HMR Guard"
                  hint="Skip automatic public/hot rewriting for Laravel/Vite"
                  checked={noVite}
                  onChange={setNoVite}
                />
              </>
            ) : null}
            <SwitchInput
              label="Permissive CORS Headers"
              hint="Inject Access-Control-Allow-Origin for cross-origin browser testing"
              checked={preventCors}
              onChange={setPreventCors}
            />
          </div>
        ) : (
          <div className="space-y-4">
            <CidrInput
              label="Allow IP CIDRs"
              value={allowCidrs}
              onChange={setAllowCidrs}
            />
            <CidrInput
              label="Deny IP CIDRs"
              value={denyCidrs}
              onChange={setDenyCidrs}
            />
            {mode !== "tcp" ? (
              <>
                <div className="grid grid-cols-2 gap-3">
                  <TextInput
                    label="Basic Auth"
                    placeholder="user:password"
                    type="password"
                    value={basicAuth}
                    onChange={setBasicAuth}
                  />
                  <TextInput
                    label="Bearer Token"
                    placeholder="Optional shared secret"
                    type="password"
                    value={bearerToken}
                    onChange={setBearerToken}
                  />
                </div>
                <TextInput
                  label="Rate Limit (req / min)"
                  placeholder="Optional (e.g. 120)"
                  value={rateLimitRpm}
                  onChange={setRateLimitRpm}
                />
                {edition === "cloud" ? (
                  <div className="space-y-3 rounded-xl border border-border/50 bg-muted/25 p-3.5">
                    <div className="flex items-center gap-1.5 text-xs font-medium text-foreground">
                      <ShieldIcon size={14} weight="duotone" />
                      <span>Cloud Edge Policies</span>
                    </div>
                    <TextInput
                      label="Allowed Emails / Domains"
                      placeholder="alice@acme.com, @acme.com"
                      value={emailAuth}
                      onChange={setEmailAuth}
                    />
                    <TextInput
                      label="Webhook Signature Verification"
                      placeholder="stripe:whsec_…"
                      type="password"
                      value={verifyWebhook}
                      onChange={setVerifyWebhook}
                    />
                  </div>
                ) : null}
              </>
            ) : null}
          </div>
        )}
      </div>
    </Sheet>
  );
}

function StringListField({
  label,
  placeholder,
  items,
  onChange,
}: {
  label: string;
  placeholder: string;
  items: string[];
  onChange: (next: string[]) => void;
}) {
  const [draft, setDraft] = useState("");
  const add = () => {
    const trimmed = draft.trim();
    if (!trimmed) return;
    onChange([...items, trimmed]);
    setDraft("");
  };
  return (
    <div className="space-y-1.5">
      <label className="text-xs font-medium text-foreground">{label}</label>
      <div className="flex items-center gap-1.5">
        <input
          type="text"
          value={draft}
          placeholder={placeholder}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              add();
            }
          }}
          className="h-9 flex-1 rounded-lg border border-input bg-background px-3 font-mono text-xs text-foreground placeholder:text-muted-foreground/60 focus:ring-2 focus:ring-ring/40 focus:outline-none"
        />
        <Button type="button" variant="outline" size="sm" onClick={add}>
          <PlusIcon size={13} />
        </Button>
      </div>
      {items.length > 0 ? (
        <div className="space-y-1 pt-1">
          {items.map((item, idx) => (
            <div
              key={`${item}-${idx}`}
              className="flex items-center justify-between rounded-md border border-border/50 bg-muted/30 px-2.5 py-1 font-mono text-xs"
            >
              <span className="truncate">{item}</span>
              <button
                type="button"
                onClick={() => onChange(items.filter((_, i) => i !== idx))}
                className="text-muted-foreground hover:text-destructive"
              >
                <TrashIcon size={13} />
              </button>
            </div>
          ))}
        </div>
      ) : null}
    </div>
  );
}
