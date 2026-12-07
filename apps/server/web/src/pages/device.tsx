import * as React from "react";
import type { DeviceCodeRecord } from "@telpora/shared";
import { CheckIcon, DevicesIcon, XIcon } from "@phosphor-icons/react";
import {
  Badge,
  Button,
  DataTable,
  type DataTableColumn,
  EmptyState,
  Form,
  PageHeader,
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

  const columns: DataTableColumn<DeviceCodeRecord, unknown>[] = [
    {
      accessorKey: "user_code",
      header: "User Code",
      cell: ({ row }) => (
        <span className="font-mono text-sm font-semibold tracking-wider">
          {row.original.user_code}
        </span>
      ),
    },
    {
      accessorKey: "client_name",
      header: "Client",
      cell: ({ row }) => <span className="text-sm">{row.original.client_name}</span>,
    },
    {
      id: "scopes",
      header: "Requested Scopes",
      enableSorting: false,
      cell: ({ row }) => (
        <div className="flex flex-wrap gap-1">
          {row.original.scopes.map((s) => (
            <Badge key={s} variant="secondary" className="font-mono text-[11px]">
              {s}
            </Badge>
          ))}
        </div>
      ),
    },
    {
      accessorKey: "expires_at",
      header: "Expires",
      cell: ({ row }) => (
        <span className="text-xs text-muted-foreground">
          {formatTimestamp(row.original.expires_at)}
        </span>
      ),
    },
    {
      id: "actions",
      header: "",
      enableSorting: false,
      cell: ({ row }) => (
        <div className="flex items-center justify-end gap-1.5">
          <Button
            size="sm"
            disabled={busy}
            onClick={() => void handleApprove(row.original.user_code)}
          >
            <CheckIcon size={15} />
            Approve
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => void handleDeny(row.original.user_code)}
          >
            <XIcon size={15} />
            Deny
          </Button>
        </div>
      ),
    },
  ];

  return (
    <div className="space-y-6">
      <PageHeader
        title="Device Login Approval"
        description="Approve pending CLI and Desktop sign-in requests."
      />

      <div className="rounded-2xl border border-border bg-card p-6">
        <Form
          onSubmit={() => void handleApprove(manualCode)}
          processing={busy}
          className="max-w-sm"
        >
          <TextInput
            name="user_code"
            label="Enter device code"
            placeholder="ABCD-EFGH"
            value={manualCode}
            onChange={(v) => setManualCode(v.toUpperCase())}
            className="font-mono tracking-wider uppercase"
            required
          />
          <div>
            <SubmitButton loadingLabel="Approving...">Approve Device</SubmitButton>
          </div>
        </Form>
      </div>

      <DataTable
        data={codes}
        columns={columns}
        loading={loading}
        getRowId={(r) => r.user_code}
        emptyState={
          <EmptyState
            icon={<DevicesIcon size={22} weight="duotone" />}
            title="No pending device requests"
            description="Run `telpora login` on a machine to initiate a device authorization request."
          />
        }
      />
    </div>
  );
}
