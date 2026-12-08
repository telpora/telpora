import * as React from "react";
import type { ApiToken } from "@telpora/shared";
import { DesktopIcon, KeyIcon, PlusIcon, TrashIcon } from "@phosphor-icons/react";
import {
  AlertBanner,
  Badge,
  Button,
  CheckboxInput,
  ConfirmDialog,
  DataTable,
  type DataTableColumn,
  EmptyState,
  Form,
  Modal,
  PageHeader,
  SecretInput,
  StatusBadge,
  SubmitButton,
  TextInput,
  toast,
} from "@telpora/ui";
import { api, formatTimestamp, PanelApiError } from "../api";

const AVAILABLE_SCOPES = [
  { id: "tunnel:http", label: "HTTP / WS / SSE tunnels" },
  { id: "tunnel:tcp", label: "Static TCP tunnels" },
  { id: "subdomains:write", label: "Manage reserved subdomains" },
  { id: "domains:write", label: "Manage custom domains" },
];

export function TokensPage() {
  const [tokens, setTokens] = React.useState<ApiToken[]>([]);
  const [loading, setLoading] = React.useState(true);
  const [createOpen, setCreateOpen] = React.useState(false);
  const [name, setName] = React.useState("");
  const [scopes, setScopes] = React.useState<string[]>([
    "tunnel:http",
    "tunnel:tcp",
  ]);
  const [submitting, setSubmitting] = React.useState(false);
  const [mintedSecret, setMintedSecret] = React.useState<string | null>(null);
  const [revokeTarget, setRevokeTarget] = React.useState<ApiToken | null>(null);
  const [revoking, setRevoking] = React.useState(false);

  const load = React.useCallback(async () => {
    setLoading(true);
    try {
      setTokens(await api.listTokens());
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to load tokens.");
    } finally {
      setLoading(false);
    }
  }, []);

  React.useEffect(() => {
    void load();
  }, [load]);

  const toggleScope = (scope: string, checked: boolean) => {
    setScopes((prev) =>
      checked ? [...prev, scope] : prev.filter((s) => s !== scope),
    );
  };

  const handleCreate = async () => {
    if (!name.trim()) return;
    setSubmitting(true);
    try {
      const created = await api.createToken({
        name: name.trim(),
        scopes: scopes.length > 0 ? scopes : ["tunnel:http", "tunnel:tcp"],
      });
      setMintedSecret(created.plaintext);
      setName("");
      setCreateOpen(false);
      toast.success("API token minted.");
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to create token.");
    } finally {
      setSubmitting(false);
    }
  };

  const handleRevoke = async () => {
    if (!revokeTarget) return;
    setRevoking(true);
    try {
      await api.revokeToken(revokeTarget.id);
      toast.success("Token revoked.");
      setRevokeTarget(null);
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to revoke token.");
    } finally {
      setRevoking(false);
    }
  };

  const columns: DataTableColumn<ApiToken, unknown>[] = [
    {
      accessorKey: "name",
      header: "Token",
      cell: ({ row }) => (
        <div className="space-y-0.5">
          <div className="font-medium">{row.original.name}</div>
          <div className="font-mono text-xs text-muted-foreground">
            {row.original.prefix}••••••••
          </div>
        </div>
      ),
    },
    {
      id: "scopes",
      header: "Scopes",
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
      id: "status",
      header: "Status",
      cell: ({ row }) =>
        row.original.revoked_at ? (
          <StatusBadge status="inactive" label="Revoked" />
        ) : (
          <StatusBadge status="active" label="Active" />
        ),
    },
    {
      accessorKey: "last_used_at",
      header: "Last Used",
      cell: ({ row }) => (
        <span className="text-xs text-muted-foreground">
          {formatTimestamp(row.original.last_used_at)}
        </span>
      ),
    },
    {
      id: "actions",
      header: "",
      enableSorting: false,
      cell: ({ row }) =>
        row.original.revoked_at ? null : (
          <div className="flex justify-end">
            <Button
              variant="ghost"
              size="sm"
              onClick={() => setRevokeTarget(row.original)}
            >
              <TrashIcon size={15} />
              Revoke
            </Button>
          </div>
        ),
    },
  ];

  const deviceTokens = React.useMemo(
    () => tokens.filter((t) => t.kind === "device"),
    [tokens],
  );
  const manualTokens = React.useMemo(
    () => tokens.filter((t) => t.kind !== "device"),
    [tokens],
  );

  return (
    <div className="space-y-6">
      <PageHeader
        title="Devices & API Tokens"
        description="Signed-in Desktop/CLI devices and manual API tokens."
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <PlusIcon size={15} />
            Create Token
          </Button>
        }
      />

      {mintedSecret ? (
        <div className="space-y-3 rounded-2xl border border-border bg-card p-5">
          <AlertBanner
            variant="warning"
            title="Copy your token now"
            description="Copy this secret now — it won't be shown again."
          />
          <SecretInput
            label="Plaintext token"
            value={mintedSecret}
            defaultRevealed
          />
          <div className="flex justify-end">
            <Button
              variant="outline"
              size="sm"
              onClick={() => setMintedSecret(null)}
            >
              Done
            </Button>
          </div>
        </div>
      ) : null}

      <div className="space-y-2.5">
        <h2 className="text-sm font-semibold text-foreground">Connected Devices</h2>
        <DataTable
          data={deviceTokens}
          columns={columns}
          loading={loading}
          getRowId={(r) => r.id}
          emptyState={
            <EmptyState
              icon={<DesktopIcon size={22} weight="duotone" />}
              title="No connected devices"
              description="Sign in from Telpora Desktop or run `telpora login` to authorize a device."
            />
          }
        />
      </div>

      <div className="space-y-2.5">
        <h2 className="text-sm font-semibold text-foreground">API Tokens</h2>
        <DataTable
          data={manualTokens}
          columns={columns}
          loading={loading}
          searchable
          searchPlaceholder="Filter tokens..."
          getRowId={(r) => r.id}
          emptyState={
            <EmptyState
              icon={<KeyIcon size={22} weight="duotone" />}
              title="No API tokens yet"
              description="Create a manual token for scripts or CI/CD."
              action={
                <Button size="sm" onClick={() => setCreateOpen(true)}>
                  <PlusIcon size={15} />
                  Create Token
                </Button>
              }
            />
          }
        />
      </div>

      <Modal
        open={createOpen}
        onOpenChange={setCreateOpen}
        title="Create API Token"
        description="Create a named Bearer token for CLI or CI access."
      >
        <Form onSubmit={handleCreate} processing={submitting}>
          <TextInput
            name="name"
            label="Token name"
            placeholder="macbook-pro"
            value={name}
            onChange={setName}
            required
          />
          <div className="space-y-2.5">
            <div className="text-sm font-medium">Scopes</div>
            {AVAILABLE_SCOPES.map((s) => (
              <CheckboxInput
                key={s.id}
                label={s.label}
                hint={s.id}
                checked={scopes.includes(s.id)}
                onChange={(checked) => toggleScope(s.id, checked)}
              />
            ))}
          </div>
          <div className="flex justify-end gap-2">
            <Button
              type="button"
              variant="outline"
              onClick={() => setCreateOpen(false)}
            >
              Cancel
            </Button>
            <SubmitButton loadingLabel="Minting...">Mint Token</SubmitButton>
          </div>
        </Form>
      </Modal>

      <ConfirmDialog
        open={Boolean(revokeTarget)}
        onOpenChange={(open) => {
          if (!open) setRevokeTarget(null);
        }}
        title="Revoke API token?"
        description={
          revokeTarget
            ? `Any client using "${revokeTarget.name}" will immediately lose access.`
            : undefined
        }
        confirmLabel="Revoke"
        loading={revoking}
        onConfirm={handleRevoke}
      />
    </div>
  );
}
