import { useEffect, useState } from "react";
import {
  FolderOpenIcon,
  GlobeIcon,
  PlugsConnectedIcon,
  ShieldIcon,
} from "@phosphor-icons/react";
import type { Edition, ManagedTunnel, RegionInfo } from "@telpora/shared";
import {
  Button,
  CidrInput,
  ComboboxInput,
  Form,
  Input,
  InputGroup,
  InputGroupActions,
  KeyValueInput,
  NumberInput,
  PasswordInput,
  PortInput,
  SegmentedControl,
  SettingRow,
  Sheet,
  Switch,
  TagInput,
  TextInput,
  UnderlineTabs,
  toast,
  type KeyValuePair,
} from "@telpora/ui";
import { extractArray } from "../lib/format";
import { ipc, pickFolderDialog } from "../lib/ipc";
import { isWindows } from "../lib/platform";
import { recordRecentFolder } from "../lib/recent-folders";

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

interface DomainOption {
  id?: string;
  name?: string;
  host?: string;
  fqdn?: string;
}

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
  const [region, setRegion] = useState("");
  const [remotePort, setRemotePort] = useState<number | "">("");
  const [spa, setSpa] = useState(true);
  const [dirListing, setDirListing] = useState(false);

  // Reserved resources for quick selection
  const [reservedSubdomains, setReservedSubdomains] = useState<string[]>([]);
  const [reservedDomains, setReservedDomains] = useState<string[]>([]);
  const [regions, setRegions] = useState<RegionInfo[]>([]);

  // Routing & Headers
  const [hostHeader, setHostHeader] = useState("");
  const [routes, setRoutes] = useState<KeyValuePair[]>([]);
  const [requestHeaders, setRequestHeaders] = useState<KeyValuePair[]>([]);
  const [responseHeaders, setResponseHeaders] = useState<KeyValuePair[]>([]);
  const [preventCors, setPreventCors] = useState(false);
  const [noVite, setNoVite] = useState(false);

  // Policies
  const [allowCidrs, setAllowCidrs] = useState<string[]>([]);
  const [denyCidrs, setDenyCidrs] = useState<string[]>([]);
  const [basicAuthUser, setBasicAuthUser] = useState("");
  const [basicAuthPass, setBasicAuthPass] = useState("");
  const [bearerToken, setBearerToken] = useState("");
  const [rateLimitRpm, setRateLimitRpm] = useState<number | "">("");
  const [emailAuth, setEmailAuth] = useState<string[]>([]);
  const [verifyWebhook, setVerifyWebhook] = useState("");

  const [starting, setStarting] = useState(false);

  useEffect(() => {
    if (!open) return;
    setMode(initialMode);
    setTarget(initialTarget);
    setTab("basics");
    // Reset previous form & sensitive policy credentials whenever the drawer reopens (`FE-H1`).
    setName("");
    setSubdomain("");
    setDomain("");
    setRegion("");
    setRemotePort("");
    setSpa(true);
    setDirListing(false);
    setHostHeader("");
    setRoutes([]);
    setRequestHeaders([]);
    setResponseHeaders([]);
    setPreventCors(false);
    setNoVite(false);
    setAllowCidrs([]);
    setDenyCidrs([]);
    setBasicAuthUser("");
    setBasicAuthPass("");
    setBearerToken("");
    setRateLimitRpm("");
    setEmailAuth([]);
    setVerifyWebhook("");

    void Promise.all([
      ipc.listSubdomains(activeProfileName).catch(() => []),
      ipc.listDomains(activeProfileName).catch(() => []),
      edition === "cloud" ? ipc.listRegions(activeProfileName).catch(() => []) : Promise.resolve([]),
    ]).then(([subsRaw, domsRaw, regs]) => {
      const subs = extractArray<DomainOption>(subsRaw)
        .map((s) => s.name ?? s.fqdn?.split(".")[0] ?? "")
        .filter(Boolean);
      const doms = extractArray<DomainOption>(domsRaw)
        .map((d) => d.host ?? d.name ?? "")
        .filter(Boolean);
      setReservedSubdomains(subs);
      setReservedDomains(doms);
      setRegions(regs);
    });
  }, [open, initialMode, initialTarget, activeProfileName, edition]);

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
      toast.error(
        mode === "static" ? "Choose a folder path." : "Enter a local port or host:port.",
      );
      return;
    }
    setStarting(true);
    try {
      const combinedBasicAuth =
        basicAuthUser.trim() && basicAuthPass
          ? `${basicAuthUser.trim()}:${basicAuthPass}`
          : basicAuthUser.trim() || null;

      const policy = {
        allow_cidrs: allowCidrs,
        deny_cidrs: denyCidrs,
        basic_auth: combinedBasicAuth,
        bearer_token: bearerToken.trim() || null,
        rate_limit_rpm: typeof rateLimitRpm === "number" ? rateLimitRpm : null,
        email_auth: edition === "cloud" ? emailAuth : [],
        verify_webhook: edition === "cloud" ? verifyWebhook.trim() || null : null,
      };

      const formattedRoutes = routes
        .filter((r) => r.key.trim() && r.value.trim())
        .map((r) => `${r.key.trim()}=${r.value.trim()}`);
      const formattedReqHeaders = requestHeaders
        .filter((h) => h.key.trim())
        .map((h) => `${h.key.trim()}: ${h.value.trim()}`);
      const formattedResHeaders = responseHeaders
        .filter((h) => h.key.trim())
        .map((h) => `${h.key.trim()}: ${h.value.trim()}`);

      let tunnel: ManagedTunnel;
      if (mode === "tcp") {
        tunnel = await ipc.startTcpTunnel({
          profile: activeProfileName ?? null,
          name: name.trim() || null,
          target: cleanTarget,
          remote_port: typeof remotePort === "number" ? remotePort : null,
          region: region || null,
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
          region: region || null,
          spa,
          dir_listing: dirListing,
          prevent_cors: preventCors,
          policy,
        });
        recordRecentFolder(cleanTarget, { spa, dirListing, name: name.trim() || null });
      } else {
        tunnel = await ipc.startHttpTunnel({
          profile: activeProfileName ?? null,
          name: name.trim() || null,
          target: cleanTarget,
          subdomain: subdomain.trim() || null,
          domain: domain.trim() || null,
          region: region || null,
          host_header: hostHeader.trim() || null,
          routes: formattedRoutes,
          request_headers: formattedReqHeaders,
          response_headers: formattedResHeaders,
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
      <Form
        processing={starting}
        onSubmit={() => void handleSubmit()}
        className="space-y-5 pb-4"
      >
        {/* Mode Switcher */}
        <SegmentedControl<"http" | "static" | "tcp">
          fullWidth
          ariaLabel="Tunnel protocol"
          value={mode}
          onValueChange={(next) => {
            setMode(next);
            if (next === "tcp" && tab === "routing") setTab("basics");
          }}
          options={[
            {
              value: "http",
              label: "HTTP",
              icon: <GlobeIcon weight={mode === "http" ? "duotone" : "regular"} />,
            },
            {
              value: "static",
              label: "Static Folder",
              icon: <FolderOpenIcon weight={mode === "static" ? "duotone" : "regular"} />,
            },
            {
              value: "tcp",
              label: "TCP",
              icon: <PlugsConnectedIcon weight={mode === "tcp" ? "duotone" : "regular"} />,
            },
          ]}
        />

        {/* Section Tabs */}
        <UnderlineTabs
          value={tab}
          onValueChange={(v) => setTab(v as DrawerTab)}
          items={[
            { id: "basics", label: "Basics" },
            ...(mode !== "tcp" ? [{ id: "routing", label: "Routing & Headers" }] : []),
            { id: "policies", label: "Access Policies" },
          ]}
        />

        {tab === "basics" ? (
          <div className="space-y-4">
            {mode === "static" ? (
              <div className="space-y-1.5">
                <label className="text-[13px] font-medium text-text-title">Folder Path</label>
                <InputGroup>
                  <Input
                    type="text"
                    placeholder={isWindows ? "C:\\path\\to\\dist" : "/path/to/dist"}
                    value={target}
                    onChange={(e) => setTarget(e.target.value)}
                    className="font-mono text-[13px]"
                  />
                  <InputGroupActions>
                    <Button
                      type="button"
                      size="xs"
                      variant="secondary"
                      onClick={() => void handleBrowseFolder()}
                    >
                      <FolderOpenIcon size={14} />
                      Browse…
                    </Button>
                  </InputGroupActions>
                </InputGroup>
              </div>
            ) : (
              <TextInput
                label={mode === "tcp" ? "Local TCP Target" : "Local Target"}
                placeholder={
                  mode === "tcp"
                    ? "5432 or localhost:5432"
                    : "3000 or http://localhost:8000"
                }
                value={target}
                onChange={setTarget}
                autoFocus
              />
            )}

            <TextInput
              label="Label"
              optional
              placeholder="e.g. api-dev"
              value={name}
              onChange={setName}
            />

            {mode === "tcp" ? (
              <PortInput
                label="Remote Port"
                optional
                placeholder="Auto-assigned if blank"
                value={remotePort}
                onChange={setRemotePort}
              />
            ) : (
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div className="space-y-1.5">
                  <TextInput
                    label="Subdomain"
                    optional
                    placeholder="e.g. demo"
                    value={subdomain}
                    onChange={setSubdomain}
                  />
                  {reservedSubdomains.length > 0 ? (
                    <div className="flex flex-wrap gap-1">
                      {reservedSubdomains.slice(0, 5).map((sub) => (
                        <button
                          key={sub}
                          type="button"
                          onClick={() => setSubdomain(sub)}
                          className="rounded-md bg-surface-recessed px-2 py-0.5 font-mono text-[10.5px] text-text-secondary transition-colors hover:bg-surface-active hover:text-foreground"
                        >
                          {sub}
                        </button>
                      ))}
                    </div>
                  ) : null}
                </div>
                <div className="space-y-1.5">
                  <TextInput
                    label="Custom Domain"
                    optional
                    placeholder="e.g. app.acme.dev"
                    value={domain}
                    onChange={setDomain}
                  />
                  {reservedDomains.length > 0 ? (
                    <div className="flex flex-wrap gap-1">
                      {reservedDomains.slice(0, 4).map((dom) => (
                        <button
                          key={dom}
                          type="button"
                          onClick={() => setDomain(dom)}
                          className="rounded-md bg-surface-recessed px-2 py-0.5 font-mono text-[10.5px] text-text-secondary transition-colors hover:bg-surface-active hover:text-foreground"
                        >
                          {dom}
                        </button>
                      ))}
                    </div>
                  ) : null}
                </div>
              </div>
            )}

            {edition === "cloud" && regions.length > 0 ? (
              <ComboboxInput
                label="Edge Region"
                optional
                placeholder="Automatic (lowest latency)"
                value={region}
                onChange={setRegion}
                options={[
                  { value: "", label: "Automatic (lowest latency)" },
                  ...regions.map((r) => ({
                    value: r.slug,
                    label: `${r.name} (${r.slug})`,
                    description: r.healthy ? "Healthy" : "Degraded",
                  })),
                ]}
              />
            ) : null}

            {mode === "static" ? (
              <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
                <SettingRow
                  title="Single-Page App Fallback"
                  description="Serve index.html for unknown routes."
                  control={<Switch checked={spa} onCheckedChange={setSpa} />}
                />
                <SettingRow
                  title="Directory Listing"
                  description="Allow browsing files when no index.html is present."
                  control={<Switch checked={dirListing} onCheckedChange={setDirListing} />}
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
                  optional
                  placeholder="rewrite or custom.local"
                  value={hostHeader}
                  onChange={setHostHeader}
                />
                <KeyValueInput
                  label="Path Prefix Routes"
                  optional
                  value={routes}
                  onChange={setRoutes}
                  keyPlaceholder="/api"
                  valuePlaceholder="localhost:8080"
                  addLabel="Add route"
                />
                <KeyValueInput
                  label="Request Headers"
                  optional
                  value={requestHeaders}
                  onChange={setRequestHeaders}
                  keyPlaceholder="X-Forwarded-Env"
                  valuePlaceholder="staging"
                  addLabel="Add header"
                />
                <KeyValueInput
                  label="Response Headers"
                  optional
                  value={responseHeaders}
                  onChange={setResponseHeaders}
                  keyPlaceholder="X-Robots-Tag"
                  valuePlaceholder="noindex"
                  addLabel="Add header"
                />
              </>
            ) : null}

            <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
              <SettingRow
                title="Allow Cross-Origin Requests (CORS)"
                description="Add Access-Control-Allow-Origin headers for browser testing."
                control={<Switch checked={preventCors} onCheckedChange={setPreventCors} />}
              />
              {mode === "http" ? (
                <SettingRow
                  title="Disable Vite Hot Reload Fix"
                  description="Skip automatic public/hot rewriting for Laravel and Vite."
                  control={<Switch checked={noVite} onCheckedChange={setNoVite} />}
                />
              ) : null}
            </div>
          </div>
        ) : (
          <div className="space-y-4">
            <CidrInput
              label="Allow IP CIDRs"
              optional
              value={allowCidrs}
              onChange={setAllowCidrs}
            />
            <CidrInput
              label="Deny IP CIDRs"
              optional
              value={denyCidrs}
              onChange={setDenyCidrs}
            />

            {mode !== "tcp" ? (
              <>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <TextInput
                    label="Basic Auth Username"
                    optional
                    placeholder="demo"
                    value={basicAuthUser}
                    onChange={setBasicAuthUser}
                  />
                  <PasswordInput
                    label="Basic Auth Password"
                    optional
                    placeholder="••••••••"
                    value={basicAuthPass}
                    onChange={setBasicAuthPass}
                  />
                </div>

                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <PasswordInput
                    label="Bearer Token"
                    optional
                    placeholder="Shared secret"
                    value={bearerToken}
                    onChange={setBearerToken}
                  />
                  <NumberInput
                    label="Rate Limit (req / min)"
                    optional
                    min={1}
                    placeholder="e.g. 120"
                    value={rateLimitRpm}
                    onChange={setRateLimitRpm}
                  />
                </div>

                {edition === "cloud" ? (
                  <div className="space-y-3.5 rounded-xl bg-card-nested p-4">
                    <div className="flex items-center gap-2 text-xs font-semibold text-text-heading">
                      <ShieldIcon size={15} weight="duotone" className="text-text-muted" />
                      <span>Cloud Access Policies</span>
                    </div>
                    <TagInput
                      label="Allowed Emails / Domains"
                      optional
                      placeholder="alice@acme.com or @acme.com"
                      value={emailAuth}
                      onChange={setEmailAuth}
                    />
                    <PasswordInput
                      label="Webhook Signature Verification"
                      optional
                      placeholder="stripe:whsec_…"
                      value={verifyWebhook}
                      onChange={setVerifyWebhook}
                    />
                  </div>
                ) : null}
              </>
            ) : null}
          </div>
        )}
      </Form>
    </Sheet>
  );
}
