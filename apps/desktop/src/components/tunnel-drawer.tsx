import { useEffect, useState } from "react";
import {
  FolderOpenIcon,
  GlobeIcon,
  PlugsConnectedIcon,
  ShieldIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type {
  Edition,
  ManagedTunnel,
  RegionInfo,
  SavedTarget,
  TargetSecretUpdates,
} from "@telpora/shared";
import {
  AlertBanner,
  Button,
  CidrInput,
  ComboboxInput,
  ConfirmDialog,
  Form,
  Input,
  InputGroup,
  InputGroupActions,
  KeyValueInput,
  NumberInput,
  PasswordInput,
  PortInput,
  SegmentedControl,
  SelectInput,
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

export interface TunnelDrawerProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initialMode?: "http" | "static" | "tcp";
  initialTarget?: string;
  initialSource?: string | null;
  savedTarget?: SavedTarget | null;
  defaultRemember?: boolean;
  isRunning?: boolean;
  edition: Edition;
  activeProfileName?: string | null;
  onStarted: (tunnel: ManagedTunnel) => void;
  onTargetChanged?: () => void;
}

type DrawerTab = "basics" | "routing" | "policies";

interface DomainOption {
  id?: string;
  name?: string;
  host?: string;
  fqdn?: string;
}

function parseRoutePairs(routes: string[]): KeyValuePair[] {
  return routes
    .map((r) => {
      const idx = r.indexOf("=");
      if (idx <= 0) return null;
      return { key: r.slice(0, idx).trim(), value: r.slice(idx + 1).trim() };
    })
    .filter((p): p is KeyValuePair => p !== null);
}

function parseHeaderPairs(headers: string[]): KeyValuePair[] {
  return headers
    .map((h) => {
      const idx = h.indexOf(":");
      if (idx <= 0) return null;
      return { key: h.slice(0, idx).trim(), value: h.slice(idx + 1).trim() };
    })
    .filter((p): p is KeyValuePair => p !== null);
}

export function TunnelDrawer({
  open,
  onOpenChange,
  initialMode = "http",
  initialTarget = "3000",
  initialSource = null,
  savedTarget = null,
  defaultRemember = false,
  isRunning = false,
  edition,
  activeProfileName,
  onStarted,
  onTargetChanged,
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
  const [proxyMode, setProxyMode] = useState<"smart" | "passthrough">("smart");
  const [localHttps, setLocalHttps] = useState<"auto" | "always" | "never">("auto");
  const [rewriteHeaders, setRewriteHeaders] = useState(true);
  const [rewriteHtml, setRewriteHtml] = useState(false);
  const [upgradeInsecure, setUpgradeInsecure] = useState(false);
  const [proxyWarnings, setProxyWarnings] = useState(true);
  const [noVite, setNoVite] = useState(false);

  // Policies & Secret clear flags (never echoes plaintext secrets)
  const [allowCidrs, setAllowCidrs] = useState<string[]>([]);
  const [denyCidrs, setDenyCidrs] = useState<string[]>([]);
  const [basicAuthUser, setBasicAuthUser] = useState("");
  const [basicAuthPass, setBasicAuthPass] = useState("");
  const [clearBasicAuth, setClearBasicAuth] = useState(false);
  const [bearerToken, setBearerToken] = useState("");
  const [clearBearerToken, setClearBearerToken] = useState(false);
  const [rateLimitRpm, setRateLimitRpm] = useState<number | "">("");
  const [emailAuth, setEmailAuth] = useState<string[]>([]);
  const [verifyWebhook, setVerifyWebhook] = useState("");
  const [clearVerifyWebhook, setClearVerifyWebhook] = useState(false);

  // Persistence controls (`ADR D28`)
  const [remember, setRemember] = useState(defaultRemember);
  const [savingOnly, setSavingOnly] = useState(false);
  const [resetConfirmOpen, setResetConfirmOpen] = useState(false);
  const [deletingSaved, setDeletingSaved] = useState(false);
  const [starting, setStarting] = useState(false);

  useEffect(() => {
    if (!open) return;
    setTab("basics");
    setResetConfirmOpen(false);
    setClearBasicAuth(false);
    setClearBearerToken(false);
    setClearVerifyWebhook(false);
    // Always clear plaintext secret inputs on reopen (`FE-H1`).
    setBasicAuthPass("");
    setBearerToken("");
    setVerifyWebhook("");

    if (savedTarget) {
      setMode(savedTarget.kind);
      setTarget(savedTarget.target);
      setName(savedTarget.name ?? "");
      setSubdomain(savedTarget.subdomain ?? "");
      setDomain(savedTarget.domain ?? "");
      setRegion(savedTarget.region ?? "");
      setRemotePort(savedTarget.remote_port ?? "");
      setSpa(savedTarget.spa);
      setDirListing(savedTarget.dir_listing);
      setHostHeader(savedTarget.host_header ?? "");
      setRoutes(parseRoutePairs(savedTarget.routes ?? []));
      setRequestHeaders(parseHeaderPairs(savedTarget.request_headers ?? []));
      setResponseHeaders(parseHeaderPairs(savedTarget.response_headers ?? []));
      setPreventCors(savedTarget.prevent_cors);
      setNoVite(savedTarget.no_vite);
      setAllowCidrs(savedTarget.policy?.allow_cidrs ?? []);
      setDenyCidrs(savedTarget.policy?.deny_cidrs ?? []);
      setBasicAuthUser(savedTarget.secrets?.basic_auth_username ?? "");
      setRateLimitRpm(savedTarget.policy?.rate_limit_rpm ?? "");
      setEmailAuth(savedTarget.policy?.email_auth ?? []);
      setRemember(true);
    } else {
      setMode(initialMode);
      setTarget(initialTarget);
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
      setRateLimitRpm("");
      setEmailAuth([]);
      setRemember(defaultRemember);
    }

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
  }, [open, initialMode, initialTarget, savedTarget, defaultRemember, activeProfileName, edition]);

  const handleBrowseFolder = async () => {
    const picked = await pickFolderDialog("Select static folder to share");
    if (picked) {
      setMode("static");
      setTarget(picked);
    }
  };

  const buildSecretUpdates = (): TargetSecretUpdates => {
    const combinedBasic =
      basicAuthUser.trim() && basicAuthPass
        ? `${basicAuthUser.trim()}:${basicAuthPass}`
        : null;
    return {
      basic_auth: clearBasicAuth
        ? { op: "clear" }
        : combinedBasic
          ? { op: "set", value: combinedBasic }
          : { op: "keep" },
      bearer_token: clearBearerToken
        ? { op: "clear" }
        : bearerToken.trim()
          ? { op: "set", value: bearerToken.trim() }
          : { op: "keep" },
      verify_webhook: clearVerifyWebhook
        ? { op: "clear" }
        : verifyWebhook.trim()
          ? { op: "set", value: verifyWebhook.trim() }
          : { op: "keep" },
    };
  };

  const buildFormattedFields = () => {
    const formattedRoutes = routes
      .filter((r) => r.key.trim() && r.value.trim())
      .map((r) => `${r.key.trim()}=${r.value.trim()}`);
    const formattedReqHeaders = requestHeaders
      .filter((h) => h.key.trim())
      .map((h) => `${h.key.trim()}: ${h.value.trim()}`);
    const formattedResHeaders = responseHeaders
      .filter((h) => h.key.trim())
      .map((h) => `${h.key.trim()}: ${h.value.trim()}`);
    return { formattedRoutes, formattedReqHeaders, formattedResHeaders };
  };

  const handleSaveOnly = async () => {
    if (!remember) return;
    const cleanTarget = target.trim();
    if (!cleanTarget) {
      toast.error(
        mode === "static" ? "Choose a folder path." : "Enter a local port or host:port.",
      );
      return;
    }
    setSavingOnly(true);
    try {
      const { formattedRoutes, formattedReqHeaders, formattedResHeaders } = buildFormattedFields();
      await ipc.saveTarget({
        id: savedTarget?.id ?? null,
        kind: mode,
        target: cleanTarget,
        source: initialSource ?? savedTarget?.source ?? null,
        name: name.trim() || null,
        subdomain: mode !== "tcp" ? subdomain.trim() || null : null,
        domain: mode !== "tcp" ? domain.trim() || null : null,
        region: region || null,
        remote_port: mode === "tcp" && typeof remotePort === "number" ? remotePort : null,
        host_header: mode === "http" ? hostHeader.trim() || null : null,
        routes: mode === "http" ? formattedRoutes : [],
        request_headers: mode === "http" ? formattedReqHeaders : [],
        response_headers: mode === "http" ? formattedResHeaders : [],
        prevent_cors: mode !== "tcp" ? preventCors : false,
        no_vite: mode === "http" ? noVite : false,
        spa: mode === "static" ? spa : false,
        dir_listing: mode === "static" ? dirListing : false,
        policy: {
          allow_cidrs: allowCidrs,
          deny_cidrs: denyCidrs,
          allow_presets: [],
          email_auth: edition === "cloud" && mode !== "tcp" ? emailAuth : [],
          rate_limit_rpm:
            mode !== "tcp" && typeof rateLimitRpm === "number" ? rateLimitRpm : null,
          max_payload_bytes: null,
        },
        secret_updates: mode !== "tcp" ? buildSecretUpdates() : {},
      });
      toast.success(
        isRunning
          ? "Saved target settings (applies on next start)."
          : "Saved target settings.",
      );
      onTargetChanged?.();
      onOpenChange(false);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setSavingOnly(false);
    }
  };

  const handleConfirmReset = async () => {
    if (!savedTarget) return;
    setDeletingSaved(true);
    try {
      await ipc.deleteSavedTarget(savedTarget.id);
      toast.success("Removed saved target settings.");
      setResetConfirmOpen(false);
      onTargetChanged?.();
      onOpenChange(false);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setDeletingSaved(false);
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
          : null;

      const policy = {
        allow_cidrs: allowCidrs,
        deny_cidrs: denyCidrs,
        basic_auth: combinedBasicAuth,
        bearer_token: bearerToken.trim() || null,
        rate_limit_rpm: typeof rateLimitRpm === "number" ? rateLimitRpm : null,
        email_auth: edition === "cloud" ? emailAuth : [],
        verify_webhook: edition === "cloud" ? verifyWebhook.trim() || null : null,
      };

      const { formattedRoutes, formattedReqHeaders, formattedResHeaders } = buildFormattedFields();
      const secretUpdates = buildSecretUpdates();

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
          apply_saved: false,
          save_target: remember,
          saved_target_id: remember ? (savedTarget?.id ?? null) : null,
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
          apply_saved: false,
          save_target: remember,
          saved_target_id: remember ? (savedTarget?.id ?? null) : null,
          secret_updates: remember ? secretUpdates : undefined,
        });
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
          proxy: {
            mode: proxyMode,
            local_https: localHttps,
            rewrite_headers: rewriteHeaders,
            rewrite_html: rewriteHtml,
            upgrade_insecure: upgradeInsecure,
            warnings: proxyWarnings,
          },
          policy,
          apply_saved: false,
          save_target: remember,
          source: initialSource ?? savedTarget?.source ?? null,
          saved_target_id: remember ? (savedTarget?.id ?? null) : null,
          secret_updates: remember ? secretUpdates : undefined,
        });
      }

      toast.success(`Tunnel started: ${tunnel.public_urls[0] ?? tunnel.name}`);
      if (remember) {
        onTargetChanged?.();
      }
      onStarted(tunnel);
      onOpenChange(false);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setStarting(false);
    }
  };

  const hasSavedBasic = Boolean(savedTarget?.secrets?.has_basic_auth) && !clearBasicAuth;
  const hasSavedBearer = Boolean(savedTarget?.secrets?.has_bearer_token) && !clearBearerToken;
  const hasSavedWebhook = Boolean(savedTarget?.secrets?.has_verify_webhook) && !clearVerifyWebhook;

  return (
    <>
    <Sheet
      open={open}
      onOpenChange={onOpenChange}
      size="lg"
      title={savedTarget ? "Configure Target" : "New Tunnel"}
      description="Expose a local HTTP service, static directory, or raw TCP port."
      footer={
        <div className="flex w-full flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-3">
            <label className="flex cursor-pointer items-center gap-2 text-xs text-text-secondary select-none">
              <Switch size="sm" checked={remember} onCheckedChange={setRemember} />
              <span>Remember settings</span>
            </label>
            {savedTarget ? (
              <Button
                variant="ghost"
                size="xs"
                className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                disabled={starting || savingOnly || deletingSaved}
                onClick={() => setResetConfirmOpen(true)}
              >
                <TrashIcon size={13} />
                Reset
              </Button>
            ) : null}
          </div>
          <div className="flex items-center gap-2">
            <Button variant="ghost" size="sm" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            {remember ? (
              <Button
                variant="outline"
                size="sm"
                disabled={starting || savingOnly}
                onClick={() => void handleSaveOnly()}
              >
                {savingOnly ? "Saving…" : "Save"}
              </Button>
            ) : null}
            <Button size="sm" disabled={starting || savingOnly} onClick={() => void handleSubmit()}>
              {starting ? "Starting…" : remember ? "Save & Start" : "Start Tunnel"}
            </Button>
          </div>
        </div>
      }
    >
      <Form
        processing={starting || savingOnly}
        onSubmit={() => void handleSubmit()}
        className="space-y-5 pb-4"
      >
        {isRunning ? (
          <AlertBanner
            variant="info"
            title="Tunnel is currently running"
            description="Saving changes updates this target's stored settings and applies on next start."
          />
        ) : null}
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
                <>
                  <SettingRow
                    title="Disable Vite Hot Reload Fix"
                    description="Skip automatic public/hot rewriting for Laravel and Vite."
                    control={<Switch checked={noVite} onCheckedChange={setNoVite} />}
                  />
                  <SettingRow
                    title="Passthrough Mode"
                    description="Forward requests and responses verbatim without header or body rewrites."
                    control={
                      <Switch
                        checked={proxyMode === "passthrough"}
                        onCheckedChange={(checked) =>
                          setProxyMode(checked ? "passthrough" : "smart")
                        }
                      />
                    }
                  />
                  {proxyMode === "smart" ? (
                    <>
                      <div className="px-4 py-3">
                        <SelectInput
                          label="Local HTTPS Detection"
                          hint="Only applies to bare hostnames; explicit http:// is never overridden."
                          value={localHttps}
                          onChange={(v: string) =>
                            setLocalHttps((v as "auto" | "always" | "never") || "auto")
                          }
                          options={[
                            { value: "auto", label: "Auto (verify :443 + CA)" },
                            { value: "always", label: "Always" },
                            { value: "never", label: "Never" },
                          ]}
                        />
                      </div>
                      <SettingRow
                        title="Rewrite Location / Link & Secure Cookies"
                        description="Upgrade same-host Location/Link headers to HTTPS and add Set-Cookie: Secure (visible in Inspector)."
                        control={
                          <Switch checked={rewriteHeaders} onCheckedChange={setRewriteHeaders} />
                        }
                      />
                      <SettingRow
                        title="Rewrite HTML URLs (Opt-in)"
                        description="Warning: may break signed URLs (e.g. URL::signedRoute()) and OAuth redirect_uri. Strips ETag; skips br/zstd."
                        control={<Switch checked={rewriteHtml} onCheckedChange={setRewriteHtml} />}
                      />
                      <SettingRow
                        title="Inject CSP upgrade-insecure-requests (Opt-in)"
                        description="Adds upgrade-insecure-requests on HTML responses only when upstream omits CSP."
                        control={
                          <Switch
                            checked={upgradeInsecure}
                            onCheckedChange={setUpgradeInsecure}
                          />
                        }
                      />
                      <SettingRow
                        title="Mixed-Content Fix Warnings"
                        description="Show a once-per-project dismissible 1-line framework fix when HTTP assets are detected."
                        control={
                          <Switch checked={proxyWarnings} onCheckedChange={setProxyWarnings} />
                        }
                      />
                    </>
                  ) : null}
                </>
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
                    onChange={(v) => {
                      setBasicAuthUser(v);
                      if (clearBasicAuth && v) setClearBasicAuth(false);
                    }}
                  />
                  <div className="space-y-1">
                    <PasswordInput
                      label="Basic Auth Password"
                      optional
                      placeholder={hasSavedBasic ? "Saved — leave blank to keep" : "••••••••"}
                      value={basicAuthPass}
                      onChange={(v) => {
                        setBasicAuthPass(v);
                        if (clearBasicAuth && v) setClearBasicAuth(false);
                      }}
                    />
                    {hasSavedBasic ? (
                      <button
                        type="button"
                        onClick={() => {
                          setClearBasicAuth(true);
                          setBasicAuthUser("");
                          setBasicAuthPass("");
                        }}
                        className="text-[11px] text-text-muted underline hover:text-destructive"
                      >
                        Clear saved Basic Auth
                      </button>
                    ) : null}
                  </div>
                </div>

                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div className="space-y-1">
                    <PasswordInput
                      label="Bearer Token"
                      optional
                      placeholder={hasSavedBearer ? "Saved — leave blank to keep" : "Shared secret"}
                      value={bearerToken}
                      onChange={(v) => {
                        setBearerToken(v);
                        if (clearBearerToken && v) setClearBearerToken(false);
                      }}
                    />
                    {hasSavedBearer ? (
                      <button
                        type="button"
                        onClick={() => {
                          setClearBearerToken(true);
                          setBearerToken("");
                        }}
                        className="text-[11px] text-text-muted underline hover:text-destructive"
                      >
                        Clear saved Bearer Token
                      </button>
                    ) : null}
                  </div>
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
                    <div className="space-y-1">
                      <PasswordInput
                        label="Webhook Signature Verification"
                        optional
                        placeholder={
                          hasSavedWebhook
                            ? `Saved (${savedTarget?.secrets?.verify_webhook_provider ?? "hmac"}) — leave blank to keep`
                            : "stripe:whsec_…"
                        }
                        value={verifyWebhook}
                        onChange={(v) => {
                          setVerifyWebhook(v);
                          if (clearVerifyWebhook && v) setClearVerifyWebhook(false);
                        }}
                      />
                      {hasSavedWebhook ? (
                        <button
                          type="button"
                          onClick={() => {
                            setClearVerifyWebhook(true);
                            setVerifyWebhook("");
                          }}
                          className="text-[11px] text-text-muted underline hover:text-destructive"
                        >
                          Clear saved Webhook secret
                        </button>
                      ) : null}
                    </div>
                  </div>
                ) : null}
              </>
            ) : null}
          </div>
        )}
      </Form>
    </Sheet>

    <ConfirmDialog
      open={resetConfirmOpen}
      onOpenChange={setResetConfirmOpen}
      title="Reset saved target settings?"
      description="This removes all remembered routing, subdomain, header, and policy settings (including stored secrets) for this target."
      confirmLabel={deletingSaved ? "Resetting…" : "Reset"}
      variant="destructive"
      onConfirm={() => void handleConfirmReset()}
    />
    </>
  );
}
