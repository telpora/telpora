import * as React from "react";
import type { ApiToken } from "@telpora/shared";
import {
  DesktopIcon,
  KeyIcon,
  PlusIcon,
  TrashIcon,
  WarningCircleIcon,
} from "@phosphor-icons/react";
import {
  Badge,
  Button,
  CheckboxInput,
  CodeBlock,
  ConfirmDialog,
  EmptyState,
  FilterGroup,
  Form,
  Modal,
  PageHeader,
  ResourceList,
  ResourceListSkeleton,
  ResourceRow,
  SearchInput,
  SecretInput,
  SectionCard,
  StatusBadge,
  SubmitButton,
  TextInput,
  UnderlineTabs,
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
  const [activeTab, setActiveTab] = React.useState<"tokens" | "devices">("tokens");
  const [statusFilter, setStatusFilter] = React.useState<"active" | "revoked" | "all">("active");
  const [search, setSearch] = React.useState("");
  const [createOpen, setCreateOpen] = React.useState(false);
  const [name, setName] = React.useState("");
  const [scopes, setScopes] = React.useState<string[]>(["tunnel:http", "tunnel:tcp"]);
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
      setActiveTab("tokens");
      toast.success("API token created.");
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

  const deviceTokens = React.useMemo(
    () => tokens.filter((t) => t.kind === "device"),
    [tokens],
  );
  const manualTokens = React.useMemo(
    () => tokens.filter((t) => t.kind !== "device"),
    [tokens],
  );

  const currentPool = activeTab === "devices" ? deviceTokens : manualTokens;

  const filtered = currentPool.filter((t) => {
    if (statusFilter === "active" && t.revoked_at) return false;
    if (statusFilter === "revoked" && !t.revoked_at) return false;
    if (search.trim()) {
      const q = search.toLowerCase();
      return (
        t.name.toLowerCase().includes(q) ||
        t.prefix.toLowerCase().includes(q) ||
        t.scopes.some((s) => s.toLowerCase().includes(q))
      );
    }
    return true;
  });

  const isFiltered = statusFilter !== "all" || Boolean(search.trim());

  return (
    <div className="space-y-6">
      <PageHeader
        title="Devices & API Tokens"
        description="Signed-in Desktop/CLI devices and manual Bearer tokens for scripts or CI/CD."
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <PlusIcon size={15} />
            Create Token
          </Button>
        }
      />

      {mintedSecret ? (
        <SectionCard
          icon={<WarningCircleIcon weight="duotone" />}
          iconTone="warning"
          title="Copy your new API token now"
          description="Plaintext secrets are never stored and cannot be revealed again after dismissing."
          actions={
            <Button variant="ghost" size="sm" onClick={() => setMintedSecret(null)}>
              Done
            </Button>
          }
        >
          <div className="space-y-3">
            <SecretInput label="API Token" value={mintedSecret} defaultRevealed />
            <CodeBlock
              title="Quick CLI login"
              code={`export TELPORA_TOKEN="${mintedSecret}"\ntelpora http 3000`}
            />
          </div>
        </SectionCard>
      ) : null}

      <UnderlineTabs
        value={activeTab}
        onValueChange={(v) => setActiveTab(v as "tokens" | "devices")}
        items={[
          {
            id: "tokens",
            label: "API Tokens",
            icon: <KeyIcon />,
            count: manualTokens.filter((t) => !t.revoked_at).length,
          },
          {
            id: "devices",
            label: "Connected Devices",
            icon: <DesktopIcon />,
            count: deviceTokens.filter((t) => !t.revoked_at).length,
          },
        ]}
      />

      <div className="flex flex-wrap items-center justify-between gap-3">
        <FilterGroup
          value={statusFilter}
          onValueChange={(v) => setStatusFilter(v as "active" | "revoked" | "all")}
          items={[
            {
              id: "active",
              label: "Active",
              count: currentPool.filter((t) => !t.revoked_at).length,
            },
            {
              id: "revoked",
              label: "Revoked",
              count: currentPool.filter((t) => Boolean(t.revoked_at)).length,
            },
            { id: "all", label: "All", count: currentPool.length },
          ]}
        />
        <SearchInput
          value={search}
          onChange={setSearch}
          placeholder="Search tokens or scopes…"
          wrapperClassName="w-full sm:w-64"
        />
      </div>

      <SectionCard flush>
        {loading ? (
          <div className="p-4">
            <ResourceListSkeleton rows={3} />
          </div>
        ) : (
          <ResourceList
            contained={false}
            emptyState={
              currentPool.length > 0 && isFiltered ? (
                <EmptyState
                  filtered
                  title="No matching tokens"
                  description="Switch status filter or clear your search query."
                  action={
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => {
                        setStatusFilter("all");
                        setSearch("");
                      }}
                    >
                      Show all
                    </Button>
                  }
                />
              ) : activeTab === "devices" ? (
                <EmptyState
                  illustrationName="devices"
                  title="No connected devices"
                  description={
                    <>
                      Sign in from Telpora Desktop or run{" "}
                      <code className="font-mono text-text-heading">telpora auth login</code> to
                      authorize a device.
                    </>
                  }
                />
              ) : (
                <EmptyState
                  illustrationName="tokens"
                  title="No API tokens yet"
                  description="Create a named Bearer token for CLI sessions, scripts, or CI/CD."
                  action={
                    <Button size="sm" onClick={() => setCreateOpen(true)}>
                      <PlusIcon size={15} />
                      Create Token
                    </Button>
                  }
                />
              )
            }
          >
            {filtered.map((token) => (
              <ResourceRow
                key={token.id}
                leading={activeTab === "devices" ? <DesktopIcon /> : <KeyIcon />}
                title={
                  <>
                    <span>{token.name}</span>
                    <span className="font-mono text-xs font-normal text-text-muted">
                      {token.prefix}••••••••
                    </span>
                  </>
                }
                subtitle={
                  <div className="space-y-1.5 pt-0.5">
                    <div className="text-xs text-text-secondary">
                      Last used: {formatTimestamp(token.last_used_at)}
                    </div>
                    {token.scopes.length > 0 ? (
                      <div className="flex flex-wrap gap-1">
                        {token.scopes.map((s) => (
                          <Badge key={s} variant="outline" className="font-mono text-[10.5px]">
                            {s}
                          </Badge>
                        ))}
                      </div>
                    ) : null}
                  </div>
                }
                status={
                  token.revoked_at ? (
                    <StatusBadge status="inactive" label="Revoked" />
                  ) : (
                    <StatusBadge status="active" label="Active" />
                  )
                }
                actions={
                  !token.revoked_at ? (
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => setRevokeTarget(token)}
                    >
                      <TrashIcon size={14} />
                      Revoke
                    </Button>
                  ) : undefined
                }
              />
            ))}
          </ResourceList>
        )}
      </SectionCard>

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
          <div className="space-y-2">
            <div className="text-xs font-medium text-text-title">Scopes</div>
            <div className="space-y-2 rounded-xl bg-card-nested p-3.5">
              {AVAILABLE_SCOPES.map((s) => (
                <CheckboxInput
                  key={s.id}
                  label={s.label}
                  checked={scopes.includes(s.id)}
                  onChange={(checked) => toggleScope(s.id, checked)}
                />
              ))}
            </div>
          </div>
          <div className="flex justify-end gap-2 pt-2">
            <Button
              type="button"
              variant="outline"
              onClick={() => setCreateOpen(false)}
            >
              Cancel
            </Button>
            <SubmitButton loadingLabel="Creating…">Create Token</SubmitButton>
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
