import { useEffect, useState } from "react";
import {
  FolderOpenIcon,
  GlobeIcon,
  LightningIcon,
  PlugsConnectedIcon,
} from "@phosphor-icons/react";
import type { DiscoveredService, ManagedTunnel, ProfileRecord } from "@telpora/shared";
import {
  Button,
  CidrInput,
  KeyValueInput,
  Modal,
  NumberInput,
  SelectInput,
  SwitchInput,
  TextInput,
  toast,
  type KeyValuePair,
} from "@telpora/ui";
import { ipc, pickFolderDialog } from "../lib/ipc";

type ShareMode = "http" | "static" | "tcp";

interface QuickShareModalProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  profiles: ProfileRecord[];
  services: DiscoveredService[];
  initialMode?: ShareMode;
  initialTarget?: string;
  onStarted: (tunnel: ManagedTunnel) => void;
}

export function QuickShareModal({
  open,
  onOpenChange,
  profiles,
  services,
  initialMode = "http",
  initialTarget = "3000",
  onStarted,
}: QuickShareModalProps) {
  const [mode, setMode] = useState<ShareMode>(initialMode);
  const [target, setTarget] = useState(initialTarget);
  const [subdomain, setSubdomain] = useState("");
  const [profile, setProfile] = useState("");
  const [hostHeader, setHostHeader] = useState("");
  const [preventCors, setPreventCors] = useState(false);
  const [spa, setSpa] = useState(true);
  const [dirListing, setDirListing] = useState(false);
  const [basicAuth, setBasicAuth] = useState("");
  const [bearerToken, setBearerToken] = useState("");
  const [allowCidrs, setAllowCidrs] = useState<string[]>([]);
  const [denyCidrs, setDenyCidrs] = useState<string[]>([]);
  const [routes, setRoutes] = useState<KeyValuePair[]>([]);
  const [reqHeaders, setReqHeaders] = useState<KeyValuePair[]>([]);
  const [remotePort, setRemotePort] = useState<number | "">("");
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) {
      setMode(initialMode);
      setTarget(initialTarget || (initialMode === "static" ? "" : "3000"));
    }
  }, [open, initialMode, initialTarget]);

  const handleBrowseFolder = async () => {
    const picked = await pickFolderDialog("Choose static directory to expose");
    if (picked) {
      setMode("static");
      setTarget(picked);
    }
  };

  const handleSubmit = async () => {
    if (!target.trim()) {
      toast.error("Enter a local port, URL, or folder path");
      return;
    }
    setBusy(true);
    try {
      const selectedProfile = profile || null;
      let started: ManagedTunnel;
      if (mode === "tcp") {
        started = await ipc.startTcpTunnel({
          profile: selectedProfile,
          target: target.trim(),
          remote_port: typeof remotePort === "number" ? remotePort : null,
          allow_cidrs: allowCidrs,
          deny_cidrs: denyCidrs,
        });
      } else if (mode === "static") {
        started = await ipc.startStaticFolderTunnel({
          profile: selectedProfile,
          folder_path: target.trim(),
          subdomain: subdomain.trim() || null,
          spa,
          dir_listing: dirListing,
          prevent_cors: preventCors,
        });
      } else {
        started = await ipc.startHttpTunnel({
          profile: selectedProfile,
          target: target.trim(),
          subdomain: subdomain.trim() || null,
          host_header: hostHeader.trim() || null,
          prevent_cors: preventCors,
          routes: routes
            .filter((r) => r.key.trim() && r.value.trim())
            .map((r) => `${r.key.trim()}=${r.value.trim()}`),
          request_headers: reqHeaders
            .filter((h) => h.key.trim())
            .map((h) => `${h.key.trim()}: ${h.value}`),
          policy: {
            basic_auth: basicAuth.trim() || null,
            bearer_token: bearerToken.trim() || null,
            allow_cidrs: allowCidrs,
            deny_cidrs: denyCidrs,
          },
        });
      }
      onStarted(started);
      onOpenChange(false);
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      open={open}
      onOpenChange={onOpenChange}
      size="lg"
      title="New Tunnel"
      description="Expose a localhost service, static folder, or raw TCP port."
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => setShowAdvanced((v) => !v)}
          >
            {showAdvanced ? "Hide Advanced Options" : "Advanced Policies & Routing"}
          </Button>
          <div className="flex items-center gap-2">
            <Button variant="outline" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button disabled={busy} onClick={() => void handleSubmit()}>
              <LightningIcon className="size-4" />
              {busy ? "Starting…" : "Start Tunnel"}
            </Button>
          </div>
        </div>
      }
    >
      <div className="max-h-[65vh] space-y-4 overflow-y-auto pr-1">
        {/* Visual Mode Cards */}
        <div className="grid grid-cols-3 gap-2">
          {(
            [
              {
                id: "http",
                label: "HTTP / HTTPS",
                hint: "Local port or .test",
                icon: <GlobeIcon size={18} weight={mode === "http" ? "duotone" : "regular"} />,
              },
              {
                id: "static",
                label: "Static Folder",
                hint: "SPA / dist directory",
                icon: <FolderOpenIcon size={18} weight={mode === "static" ? "duotone" : "regular"} />,
              },
              {
                id: "tcp",
                label: "Raw TCP",
                hint: "DB / SSH / Redis",
                icon: <PlugsConnectedIcon size={18} weight={mode === "tcp" ? "duotone" : "regular"} />,
              },
            ] as const
          ).map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={() => setMode(item.id)}
              className={`flex flex-col items-start gap-1 rounded-xl border p-3 text-left transition-colors ${
                mode === item.id
                  ? "border-brand-accent/60 bg-brand-accent-soft text-foreground"
                  : "border-border bg-background/60 text-muted-foreground hover:bg-accent/50 hover:text-foreground"
              }`}
            >
              <span className={mode === item.id ? "text-foreground dark:text-brand-accent" : ""}>
                {item.icon}
              </span>
              <span className="text-xs font-semibold">{item.label}</span>
              <span className="text-[10.5px] opacity-75">{item.hint}</span>
            </button>
          ))}
        </div>

        {/* Discovered Services Quick Fill */}
        {mode === "http" && services.length > 0 && (
          <div className="space-y-1.5">
            <span className="text-[11px] font-medium text-muted-foreground">
              Detected Local Services
            </span>
            <div className="flex flex-wrap gap-1.5">
              {services.slice(0, 6).map((svc) => (
                <button
                  key={svc.id}
                  type="button"
                  onClick={() => setTarget(svc.target_url)}
                  className="inline-flex items-center gap-1 rounded-lg border border-border bg-background/70 px-2.5 py-1 font-mono text-[11px] text-muted-foreground transition-colors hover:border-brand-accent/50 hover:text-foreground"
                >
                  <span>{svc.name}</span>
                  {svc.port ? <span className="opacity-60">:{svc.port}</span> : null}
                </button>
              ))}
            </div>
          </div>
        )}

        {/* Target input */}
        {mode === "static" ? (
          <div className="flex items-end gap-2">
            <div className="flex-1">
              <TextInput
                label="Local Directory Path"
                value={target}
                onChange={setTarget}
                placeholder="/Users/you/project/dist"
              />
            </div>
            <Button type="button" variant="outline" onClick={() => void handleBrowseFolder()}>
              <FolderOpenIcon className="size-4" />
              Browse…
            </Button>
          </div>
        ) : (
          <TextInput
            label={mode === "tcp" ? "Local TCP Target" : "Local Target"}
            value={target}
            onChange={setTarget}
            placeholder={
              mode === "tcp"
                ? "127.0.0.1:5432 or 5432"
                : "3000, http://127.0.0.1:8000, or myapp.test"
            }
          />
        )}

        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          {mode !== "tcp" ? (
            <TextInput
              label="Subdomain"
              optional
              value={subdomain}
              onChange={setSubdomain}
              placeholder="auto-generated if blank"
            />
          ) : (
            <NumberInput
              label="Requested Remote Port"
              optional
              value={remotePort}
              onChange={setRemotePort}
              placeholder="Auto-assign"
            />
          )}
          <SelectInput
            label="Profile"
            value={profile}
            onChange={setProfile}
            options={[
              { value: "", label: "Active default profile" },
              ...profiles.map((p) => ({ value: p.name, label: `${p.name} (${p.edition})` })),
            ]}
          />
        </div>

        {mode === "static" && (
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
            <SwitchInput label="SPA Fallback (index.html)" checked={spa} onChange={setSpa} />
            <SwitchInput
              label="Directory Listing"
              checked={dirListing}
              onChange={setDirListing}
            />
          </div>
        )}

        {mode !== "tcp" && (
          <SwitchInput
            label="Prevent CORS"
            hint="Inject permissive Access-Control-Allow-* headers and answer OPTIONS locally."
            checked={preventCors}
            onChange={setPreventCors}
          />
        )}

        {/* Advanced Security Policies & Routing */}
        {showAdvanced && (
          <div className="space-y-3 rounded-xl border border-border bg-background/50 p-3.5">
            {mode === "http" && (
              <>
                <TextInput
                  label="Host Header Mode"
                  optional
                  value={hostHeader}
                  onChange={setHostHeader}
                  placeholder="rewrite | preserve | custom.local"
                />
                <KeyValueInput
                  label="Path-Prefix Routes"
                  optional
                  value={routes}
                  onChange={setRoutes}
                  keyPlaceholder="/api"
                  valuePlaceholder="127.0.0.1:8000"
                  addLabel="Add route"
                />
                <KeyValueInput
                  label="Inject Request Headers"
                  optional
                  value={reqHeaders}
                  onChange={setReqHeaders}
                  keyPlaceholder="X-Custom-Header"
                  valuePlaceholder="value"
                  addLabel="Add header"
                />
              </>
            )}

            {mode !== "tcp" && (
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <TextInput
                  label="Edge Basic Auth"
                  optional
                  value={basicAuth}
                  onChange={setBasicAuth}
                  placeholder="user:pass"
                />
                <TextInput
                  label="Edge Bearer Token"
                  optional
                  value={bearerToken}
                  onChange={setBearerToken}
                  placeholder="secret-token"
                />
              </div>
            )}

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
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
            </div>
          </div>
        )}
      </div>
    </Modal>
  );
}
