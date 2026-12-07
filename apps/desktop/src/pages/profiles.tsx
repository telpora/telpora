import { useState } from "react";
import {
  CheckCircleIcon,
  KeyIcon,
  PlusIcon,
  SignInIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { Edition, ProfileRecord, ProfileSnapshot } from "@telpora/shared";
import {
  AlertBanner,
  Badge,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  CopyButton,
  Modal,
  PageHeader,
  PasswordInput,
  SelectInput,
  StatusBadge,
  TextInput,
  toast,
} from "@telpora/ui";
import { ipc, openExternalUrl, type DeviceCodeResponse } from "../lib/ipc";

interface ProfilesPageProps {
  profiles: ProfileRecord[];
  activeSnapshot: ProfileSnapshot | null;
  onRefresh: () => void;
}

export function ProfilesPage({
  profiles,
  activeSnapshot,
  onRefresh,
}: ProfilesPageProps) {
  const [name, setName] = useState("");
  const [serverUrl, setServerUrl] = useState("http://127.0.0.1:8080");
  const [edition, setEdition] = useState<string>("server");
  const [region, setRegion] = useState("");

  // Token modal
  const [tokenModal, setTokenModal] = useState<{
    profile: string;
    slot: "interactive" | "mcp";
  } | null>(null);
  const [tokenInput, setTokenInput] = useState("");

  // RFC 8628 Device Flow modal
  const [deviceProfile, setDeviceProfile] = useState<ProfileRecord | null>(null);
  const [deviceSlotMcp, setDeviceSlotMcp] = useState(false);
  const [deviceCode, setDeviceCode] = useState<DeviceCodeResponse | null>(null);
  const [deviceStatus, setDeviceStatus] = useState<string>("");

  const handleCreate = async () => {
    if (!name.trim() || !serverUrl.trim()) return;
    try {
      await ipc.saveProfile({
        name: name.trim(),
        server_url: serverUrl.trim(),
        edition: edition as Edition,
        default_region: region.trim() || null,
      });
      setName("");
      setRegion("");
      toast.success("Profile saved");
      onRefresh();
    } catch (err) {
      toast.error(String(err));
    }
  };

  const handleSaveToken = async () => {
    if (!tokenModal || !tokenInput.trim()) return;
    try {
      await ipc.storeProfileToken(tokenModal.profile, tokenModal.slot, tokenInput.trim());
      toast.success(`Stored ${tokenModal.slot} token in OS Keychain`);
      setTokenInput("");
      setTokenModal(null);
      onRefresh();
    } catch (err) {
      toast.error(String(err));
    }
  };

  const startDeviceFlow = async (p: ProfileRecord, mcp: boolean) => {
    setDeviceProfile(p);
    setDeviceSlotMcp(mcp);
    setDeviceCode(null);
    setDeviceStatus("Requesting device code…");
    try {
      const code = await ipc.startDeviceLogin(p.server_url, mcp);
      setDeviceCode(code);
      setDeviceStatus("Waiting for browser approval…");
      const url = code.verification_uri_complete || code.verification_uri;
      await openExternalUrl(url);
    } catch (err) {
      setDeviceStatus(String(err));
    }
  };

  const pollDeviceOnce = async () => {
    if (!deviceProfile || !deviceCode) return;
    try {
      const res = await ipc.pollDeviceLogin(
        deviceProfile.name,
        deviceCode.device_code,
        deviceSlotMcp,
      );
      if (res.status === "approved") {
        toast.success(`Signed in (${deviceSlotMcp ? "MCP" : "Interactive"} slot)`);
        setDeviceProfile(null);
        setDeviceCode(null);
        onRefresh();
      } else {
        setDeviceStatus(`Status: ${res.status}`);
      }
    } catch (err) {
      setDeviceStatus(String(err));
    }
  };

  return (
    <div className="space-y-6">
      <PageHeader
        title="Profiles & Credentials"
        description="Connect to self-hosted Telpora servers and Telpora Cloud workspaces."
      />

      {activeSnapshot && (
        <AlertBanner
          variant={activeSnapshot.reachable ? "success" : "warning"}
          title={`Active Profile: ${activeSnapshot.profile.name} (${activeSnapshot.profile.edition})`}
          description={
            activeSnapshot.reachable
              ? `${activeSnapshot.profile.server_url} · ${
                  activeSnapshot.whoami?.email || "Reachable (unauthenticated)"
                }`
              : `${activeSnapshot.profile.server_url} · ${activeSnapshot.error || "Unreachable"}`
          }
        />
      )}

      <div className="grid grid-cols-1 gap-6 lg:grid-cols-[1fr_360px]">
        {/* Configured Profiles */}
        <div className="space-y-3">
          {profiles.map((p) => (
            <Card key={p.name}>
              <CardContent className="space-y-3 p-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <span className="text-base font-semibold">{p.name}</span>
                    {p.active && <StatusBadge status="active" label="Active" />}
                    <Badge variant="outline" className="font-mono text-[10px] uppercase">
                      {p.edition}
                    </Badge>
                    {p.default_region && (
                      <Badge variant="secondary" className="font-mono text-[10px]">
                        region: {p.default_region}
                      </Badge>
                    )}
                  </div>
                  <div className="flex items-center gap-1.5">
                    {!p.active && (
                      <Button
                        size="xs"
                        variant="outline"
                        onClick={() => void ipc.selectProfile(p.name).then(onRefresh)}
                      >
                        <CheckCircleIcon className="size-3.5" />
                        Set Active
                      </Button>
                    )}
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      onClick={() =>
                        void ipc
                          .deleteProfile(p.name)
                          .then(() => {
                            toast.success(`Removed profile '${p.name}'`);
                            onRefresh();
                          })
                          .catch((e) => toast.error(String(e)))
                      }
                    >
                      <TrashIcon className="size-3.5 text-destructive" />
                    </Button>
                  </div>
                </div>

                <p className="font-mono text-xs text-muted-foreground">{p.server_url}</p>

                <div className="flex flex-wrap items-center gap-2 pt-1">
                  <StatusBadge
                    status={p.interactive_token_configured ? "active" : "inactive"}
                    label={
                      p.interactive_token_configured
                        ? "Interactive Token Set"
                        : "No Interactive Token"
                    }
                  />
                  <StatusBadge
                    status={p.mcp_token_configured ? "info" : "inactive"}
                    label={p.mcp_token_configured ? "MCP Slot Set" : "No MCP Token"}
                  />
                </div>

                <div className="flex flex-wrap items-center gap-2 border-t border-border pt-3">
                  <Button
                    size="xs"
                    variant="outline"
                    onClick={() => setTokenModal({ profile: p.name, slot: "interactive" })}
                  >
                    <KeyIcon className="size-3.5" />
                    Set Token
                  </Button>
                  <Button
                    size="xs"
                    variant="outline"
                    onClick={() => setTokenModal({ profile: p.name, slot: "mcp" })}
                  >
                    <KeyIcon className="size-3.5" />
                    Set MCP Token
                  </Button>
                  <Button
                    size="xs"
                    variant="secondary"
                    onClick={() => void startDeviceFlow(p, false)}
                  >
                    <SignInIcon className="size-3.5" />
                    Browser Login
                  </Button>
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => void startDeviceFlow(p, true)}
                  >
                    Browser MCP Login
                  </Button>
                </div>
              </CardContent>
            </Card>
          ))}
        </div>

        {/* Add Profile Form */}
        <Card className="h-fit">
          <CardHeader>
            <CardTitle className="text-base">Add / Update Profile</CardTitle>
            <CardDescription>
              Zero hardcoded URLs — point to localhost, self-hosted VPS, or Telpora Cloud.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <TextInput
              label="Profile Name"
              value={name}
              onChange={setName}
              placeholder="local-server or cloud-prod"
            />
            <TextInput
              label="Server Base URL"
              value={serverUrl}
              onChange={setServerUrl}
              placeholder="https://cloud.telpora.com"
            />
            <SelectInput
              label="Edition"
              value={edition}
              onChange={setEdition}
              options={[
                { value: "server", label: "Self-Hosted Server" },
                { value: "cloud", label: "Telpora Cloud" },
              ]}
            />
            <TextInput
              label="Default Region"
              optional
              value={region}
              onChange={setRegion}
              placeholder="auto"
            />
            <Button className="w-full" onClick={() => void handleCreate()}>
              <PlusIcon className="size-4" />
              Save Profile
            </Button>
          </CardContent>
        </Card>
      </div>

      {/* Store Keychain Token Modal */}
      <Modal
        open={Boolean(tokenModal)}
        onOpenChange={(open) => {
          if (!open) setTokenModal(null);
        }}
        title={`Store ${tokenModal?.slot === "mcp" ? "MCP (`tlp_mcp_`)" : "Interactive"} Token`}
        description={`Stored securely in your OS Keychain for '${tokenModal?.profile ?? ""}'.`}
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="outline" onClick={() => setTokenModal(null)}>
              Cancel
            </Button>
            <Button onClick={() => void handleSaveToken()}>Save to Keychain</Button>
          </div>
        }
      >
        <PasswordInput
          label="API Token"
          value={tokenInput}
          onChange={setTokenInput}
          placeholder={tokenModal?.slot === "mcp" ? "tlp_mcp_..." : "tlp_usr_... or tlp_srv_..."}
        />
      </Modal>

      {/* RFC 8628 Device Flow Modal */}
      <Modal
        open={Boolean(deviceProfile)}
        onOpenChange={(open) => {
          if (!open) setDeviceProfile(null);
        }}
        title="Browser Device Authorization"
        description={deviceProfile ? `Signing in to ${deviceProfile.server_url}` : ""}
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="outline" onClick={() => setDeviceProfile(null)}>
              Close
            </Button>
            {deviceCode && (
              <Button onClick={() => void pollDeviceOnce()}>Check Approval</Button>
            )}
          </div>
        }
      >
        <div className="space-y-3">
          {deviceCode && (
            <div className="flex items-center justify-between rounded-xl border border-border bg-background p-4">
              <div>
                <p className="text-xs text-muted-foreground">Verification Code</p>
                <p className="font-mono text-2xl font-bold tracking-widest">
                  {deviceCode.user_code}
                </p>
              </div>
              <CopyButton value={deviceCode.user_code} />
            </div>
          )}
          <p className="text-xs text-muted-foreground">{deviceStatus}</p>
        </div>
      </Modal>
    </div>
  );
}
