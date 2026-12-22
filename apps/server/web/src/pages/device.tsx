import * as React from "react";
import type { DeviceCodeRecord } from "@telpora/shared";
import {
  CheckIcon,
  DevicesIcon,
  TerminalWindowIcon,
  XIcon,
} from "@phosphor-icons/react";
import {
  Badge,
  Button,
  EmptyState,
  Form,
  PageHeader,
  ResourceList,
  ResourceListSkeleton,
  ResourceRow,
  SectionCard,
  SplitLayout,
  SubmitButton,
  TextInput,
  toast,
} from "@telpora/ui";
import { api, formatTimestamp, PanelApiError } from "../api";

export function DevicePage() {
  const [codes, setCodes] = React.useState<DeviceCodeRecord[]>([]);
  const [loading, setLoading] = React.useState(true);
  const [manualCode, setManualCode] = React.useState(() => {
    const params = new URLSearchParams(window.location.search);
    return params.get("user_code") ?? "";
  });
  const [busy, setBusy] = React.useState(false);

  const load = React.useCallback(async () => {
    setLoading(true);
    try {
      setCodes(await api.listDeviceCodes());
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to load device codes.");
    } finally {
      setLoading(false);
    }
  }, []);

  React.useEffect(() => {
    void load();
  }, [load]);

  const handleApprove = async (code: string) => {
    if (!code.trim()) return;
    setBusy(true);
    try {
      await api.approveDevice(code.trim().toUpperCase());
      toast.success(`Device ${code.trim().toUpperCase()} approved.`);
      setManualCode("");
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to approve device.");
    } finally {
      setBusy(false);
    }
  };

  const handleDeny = async (code: string) => {
    setBusy(true);
    try {
      await api.denyDevice(code);
      toast.success(`Device ${code} denied.`);
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to deny device.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-6">
      <PageHeader
        title="Device Login Approval"
        description="Approve pending CLI and Desktop sign-in codes initiated against this personal server."
      />

      <SplitLayout
        asideWidth="md"
        aside={
          <SectionCard
            icon={<TerminalWindowIcon weight="duotone" />}
            iconTone="accent"
            title="Approve by Code"
            description="Paste the 8-character code shown in your terminal after running telpora auth login."
          >
            <Form
              onSubmit={() => void handleApprove(manualCode)}
              processing={busy}
            >
              <TextInput
                name="user_code"
                label="Device verification code"
                placeholder="ABCD-EFGH"
                value={manualCode}
                onChange={(v) => setManualCode(v.toUpperCase())}
                className="font-mono tracking-wider uppercase"
                required
              />
              <SubmitButton className="w-full" loadingLabel="Approving…">
                Approve Device
              </SubmitButton>
            </Form>
          </SectionCard>
        }
      >
        <SectionCard
          flush
          title="Pending Authorization Requests"
          badge={
            codes.length > 0 ? (
              <Badge variant="secondary" className="font-mono text-[11px]">
                {codes.length}
              </Badge>
            ) : undefined
          }
        >
          {loading ? (
            <div className="p-4">
              <ResourceListSkeleton rows={3} />
            </div>
          ) : (
            <ResourceList
              contained={false}
              emptyState={
                <EmptyState
                  illustrationName="devices"
                  title="No pending device requests"
                  description={
                    <>
                      Run <code className="font-mono text-text-heading">telpora auth login</code> on a
                      machine to initiate a device authorization request.
                    </>
                  }
                />
              }
            >
              {codes.map((item) => (
                <ResourceRow
                  key={item.user_code}
                  leading={<DevicesIcon />}
                  title={
                    <>
                      <span className="font-mono text-sm font-semibold tracking-wider">
                        {item.user_code}
                      </span>
                      <span className="text-xs font-normal text-text-secondary">
                        {item.client_name}
                      </span>
                    </>
                  }
                  subtitle={
                    <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                      {item.scopes.map((s) => (
                        <Badge key={s} variant="secondary" className="font-mono text-[10.5px]">
                          {s}
                        </Badge>
                      ))}
                      <span>· Expires {formatTimestamp(item.expires_at)}</span>
                    </div>
                  }
                  actions={
                    <div className="flex items-center gap-1.5">
                      <Button
                        size="sm"
                        disabled={busy}
                        onClick={() => void handleApprove(item.user_code)}
                      >
                        <CheckIcon size={14} />
                        Approve
                      </Button>
                      <Button
                        variant="outline"
                        size="sm"
                        disabled={busy}
                        onClick={() => void handleDeny(item.user_code)}
                      >
                        <XIcon size={14} />
                        Deny
                      </Button>
                    </div>
                  }
                />
              ))}
            </ResourceList>
          )}
        </SectionCard>
      </SplitLayout>
    </div>
  );
}
