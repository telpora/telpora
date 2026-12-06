import * as React from "react";
import { LockKeyIcon, ShieldCheckIcon, TrashIcon } from "@phosphor-icons/react";
import {
  AlertBanner,
  Badge,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  ConfirmDialog,
  DataTable,
  EmptyState,
  KeyValueList,
  PageHeader,
  StatusBadge,
  TextInput,
  toast,
  type DataTableColumn,
} from "@telpora/ui";
import {
  confirmMcpPortOverride,
  revokeMcpPortOverride,
  type McpPolicyState,
  type McpPortOverride,
  type ProfileSnapshot,
} from "../lib/ipc";

interface McpPageProps {
  snapshot: ProfileSnapshot;
  policy: McpPolicyState;
  onPolicyChange: (next: McpPolicyState) => void;
}

const PORT_LABELS: Record<number, string> = {
  22: "SSH",
  2375: "Docker Daemon",
  2376: "Docker TLS",
  3306: "MySQL",
  5432: "PostgreSQL",
  6379: "Redis",
  9200: "Elasticsearch",
  27017: "MongoDB",
};

export function McpPage({ snapshot, policy, onPolicyChange }: McpPageProps) {
  const [confirmPort, setConfirmPort] = React.useState<number | null>(null);
  const [reason, setReason] = React.useState("");
  const [working, setWorking] = React.useState(false);

  const overriddenPorts = React.useMemo(
    () => new Set(policy.overrides.map((o) => o.port)),
    [policy.overrides],
  );

  const handleConfirmUnlock = async () => {
    if (confirmPort === null) return;
    setWorking(true);
    try {
      const next = await confirmMcpPortOverride({
        port: confirmPort,
        reason,
        confirmation_phrase: `ALLOW PORT ${confirmPort}`,
      });
      onPolicyChange(next);
      toast.success(`Out-of-band MCP override approved for localhost:${confirmPort}`);
      setConfirmPort(null);
      setReason("");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to approve override");
    } finally {
      setWorking(false);
    }
  };

  const handleRevoke = async (port: number) => {
    setWorking(true);
    try {
      const next = await revokeMcpPortOverride(port);
      onPolicyChange(next);
      toast.success(`Re-locked sensitive port ${port}`);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to revoke override");
    } finally {
      setWorking(false);
    }
  };

  const overrideColumns: DataTableColumn<McpPortOverride>[] = [
    {
      accessorKey: "port",
      header: "Port",
      cell: ({ row }) => (
        <span className="font-mono text-xs font-semibold text-foreground">
          127.0.0.1:{row.original.port}
        </span>
      ),
    },
    {
      accessorKey: "reason",
      header: "Reason",
      cell: ({ row }) => (
        <span className="text-xs text-muted-foreground">{row.original.reason}</span>
      ),
    },
    {
      accessorKey: "confirmed_out_of_band",
      header: "Verification",
      cell: () => <StatusBadge status="warning" label="Human Confirmed" />,
    },
    {
      id: "actions",
      header: "",
      cell: ({ row }) => (
        <div className="flex justify-end">
          <Button
            variant="ghost"
            size="sm"
            disabled={working}
            onClick={() => void handleRevoke(row.original.port)}
          >
            <TrashIcon size={15} />
            Revoke
          </Button>
        </div>
      ),
    },
  ];

  return (
    <div className="space-y-6">
      <PageHeader
        eyebrow="Local Agent Guardrails · telpora mcp"
        title="MCP Security & Port Allowlist"
        description="Defense-in-depth guardrails for local coding agents (Cursor, Claude Code, Antigravity, Codex, Windsurf)."
      />

      <AlertBanner
        variant="warning"
        title="Non-Self-Service Port Allowlist"
        description="Editing a repository's telpora.toml can NEVER unlock a hard-blocked port. Overrides live in user-protected Desktop config and require explicit out-of-band human confirmation below."
      />

      <Card>
        <CardHeader>
          <CardTitle className="text-sm">Active MCP Isolation Policy</CardTitle>
          <CardDescription>
            Enforced locally in apps/cli across both cloud and self-hosted server profiles.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <KeyValueList
            items={[
              {
                label: "Token Slot Isolation",
                value:
                  snapshot.capabilities.edition === "cloud"
                    ? "Dedicated tlp_mcp_ OS Keychain slot (never reads tlp_usr_)"
                    : "Self-hosted tlp_srv_ with local tlp_mcp_ privilege ceiling",
              },
              {
                label: "Target Host Guardrail",
                value: policy.localhost_only
                  ? "127.0.0.1 / localhost only (LAN, RFC1918, metadata blocked)"
                  : "Unrestricted",
              },
              {
                label: "Ephemeral Tunnel TTL",
                value: `${policy.default_ttl_minutes} minutes auto-close`,
                mono: true,
              },
              {
                label: "AI Output Hygiene",
                value: "Redacts Authorization, Cookie, Set-Cookie, X-Api-Key, Stripe-Signature",
              },
            ]}
          />
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle className="text-sm">Hard-Blocked Sensitive Local Ports</CardTitle>
          <CardDescription>
            Click Unlock to grant an explicit out-of-band human confirmation for a specific port.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
            {policy.hard_blocked_ports.map((port) => {
              const unlocked = overriddenPorts.has(port);
              return (
                <div
                  key={port}
                  className="flex items-center justify-between rounded-xl border border-border bg-background/60 px-3 py-2.5"
                >
                  <div className="min-w-0">
                    <div className="font-mono text-xs font-semibold text-foreground">
                      :{port}
                    </div>
                    <div className="truncate text-[11px] text-muted-foreground">
                      {PORT_LABELS[port] ?? "Sensitive"}
                    </div>
                  </div>
                  {unlocked ? (
                    <Badge variant="outline" className="text-warning">
                      Allowed
                    </Badge>
                  ) : (
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => {
                        setReason("");
                        setConfirmPort(port);
                      }}
                    >
                      <LockKeyIcon size={14} />
                      Unlock
                    </Button>
                  )}
                </div>
              );
            })}
          </div>
        </CardContent>
      </Card>

      <div className="space-y-2">
        <h2 className="text-sm font-medium text-foreground">
          Approved Out-of-Band Port Overrides
        </h2>
        <DataTable
          data={policy.overrides}
          columns={overrideColumns}
          emptyState={
            <EmptyState
              icon={<ShieldCheckIcon size={22} weight="duotone" />}
              title="All sensitive ports locked"
              description="No local MCP port overrides are currently active. Coding agents cannot expose databases, SSH, or Docker sockets."
            />
          }
        />
      </div>

      <ConfirmDialog
        open={confirmPort !== null}
        onOpenChange={(open) => {
          if (!open) setConfirmPort(null);
        }}
        title={
          confirmPort !== null
            ? `Unlock localhost:${confirmPort} for MCP agents?`
            : "Unlock sensitive port?"
        }
        description={
          confirmPort !== null ? (
            <div className="space-y-3">
              <p>
                Port <strong>{confirmPort}</strong> ({PORT_LABELS[confirmPort] ?? "sensitive service"}) is hard-blocked by default to prevent prompt-injected coding agents from exposing local infrastructure.
              </p>
              <TextInput
                name="override_reason"
                label="Audit Reason"
                optional
                placeholder="e.g. Temporary local staging debug"
                value={reason}
                onChange={setReason}
              />
            </div>
          ) : undefined
        }
        confirmPhrase={confirmPort !== null ? `ALLOW PORT ${confirmPort}` : undefined}
        confirmLabel="Approve Out-of-Band Override"
        variant="destructive"
        loading={working}
        onConfirm={handleConfirmUnlock}
      />
    </div>
  );
}
