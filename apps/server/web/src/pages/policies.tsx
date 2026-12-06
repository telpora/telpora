import * as React from "react";
import type { Policy, PolicyTargetKind } from "@telpora/shared";
import { ShieldCheckIcon, SlidersHorizontalIcon } from "@phosphor-icons/react";
import {
  Badge,
  Button,
  CidrInput,
  DataTable,
  type DataTableColumn,
  EmptyState,
  Form,
  PageHeader,
  PasswordInput,
  Sheet,
  SubmitButton,
  SwitchInput,
  TextInput,
  toast,
} from "@telpora/ui";
import { api, PanelApiError, sha256Hex } from "../api";

interface PolicyRow {
  key: string;
  kind: PolicyTargetKind;
  id: string;
  label: string;
  policy: Policy | null;
}

export interface PoliciesPageProps {
  baseDomain: string;
}

export function PoliciesPage({ baseDomain }: PoliciesPageProps) {
  const [rows, setRows] = React.useState<PolicyRow[]>([]);
  const [loading, setLoading] = React.useState(true);
  const [editing, setEditing] = React.useState<PolicyRow | null>(null);
  const [saving, setSaving] = React.useState(false);

  // Policy editor fields
  const [ipAllow, setIpAllow] = React.useState<string[]>([]);
  const [basicEnabled, setBasicEnabled] = React.useState(false);
  const [basicUser, setBasicUser] = React.useState("");
  const [basicPass, setBasicPass] = React.useState("");
  const [existingPassHash, setExistingPassHash] = React.useState("");
  const [hmacEnabled, setHmacEnabled] = React.useState(false);
  const [hmacHeader, setHmacHeader] = React.useState("X-Hub-Signature-256");
  const [hmacSecret, setHmacSecret] = React.useState("");
  const [hmacPrefix, setHmacPrefix] = React.useState("sha256=");

  const load = React.useCallback(async () => {
    setLoading(true);
    try {
      const overview = await api.listPolicies();
      const next: PolicyRow[] = [
        ...overview.subdomains.map((s) => ({
          key: `subdomain:${s.id}`,
          kind: "subdomain" as const,
          id: s.id,
          label: `${s.name}.${baseDomain}`,
          policy: s.policy,
        })),
        ...overview.domains.map((d) => ({
          key: `domain:${d.id}`,
          kind: "domain" as const,
          id: d.id,
          label: d.host,
          policy: d.policy,
        })),
        ...overview.tcp_ports.map((t) => ({
          key: `tcp:${t.id}`,
          kind: "tcp" as const,
          id: t.id,
          label: `TCP :${t.port}`,
          policy: t.policy,
        })),
      ];
      setRows(next);
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to load policies.");
    } finally {
      setLoading(false);
    }
  }, [baseDomain]);

  React.useEffect(() => {
    void load();
  }, [load]);

  const openEditor = (row: PolicyRow) => {
    setEditing(row);
    const p = row.policy;
    setIpAllow(p?.ip_allow ?? []);
    setBasicEnabled(Boolean(p?.basic_auth));
    setBasicUser(p?.basic_auth?.username ?? "");
    setBasicPass("");
    setExistingPassHash(p?.basic_auth?.password_sha256 ?? "");
    setHmacEnabled(Boolean(p?.hmac));
    setHmacHeader(p?.hmac?.header ?? "X-Hub-Signature-256");
    setHmacSecret(p?.hmac?.secret ?? "");
    setHmacPrefix(p?.hmac?.prefix ?? "sha256=");
  };

  const handleSave = async () => {
    if (!editing) return;
    setSaving(true);
    try {
      let basicAuth: Policy["basic_auth"] = null;
      if (basicEnabled && editing.kind !== "tcp") {
        const hash = basicPass
          ? await sha256Hex(basicPass)
          : existingPassHash;
        if (!basicUser.trim() || !hash) {
          toast.error("Basic Auth requires both a username and password.");
          setSaving(false);
          return;
        }
        basicAuth = { username: basicUser.trim(), password_sha256: hash };
      }

      let hmac: Policy["hmac"] = null;
      if (hmacEnabled && editing.kind !== "tcp") {
        if (!hmacHeader.trim() || !hmacSecret.trim()) {
          toast.error("HMAC verification requires a header name and shared secret.");
          setSaving(false);
          return;
        }
        hmac = {
          header: hmacHeader.trim(),
          secret: hmacSecret.trim(),
          algorithm: "sha256",
          prefix: hmacPrefix.trim() || null,
        };
      }

      const hasAny = Boolean(basicAuth || hmac || ipAllow.length > 0);
      const payload: Policy | null = hasAny
        ? { basic_auth: basicAuth, ip_allow: ipAllow, hmac }
        : null;

      await api.updatePolicy(editing.kind, editing.id, payload);
      toast.success(`Policy updated for ${editing.label}.`);
      setEditing(null);
      await load();
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to save policy.");
    } finally {
      setSaving(false);
    }
  };

  const columns: DataTableColumn<PolicyRow, unknown>[] = [
    {
      accessorKey: "label",
      header: "Route Target",
      cell: ({ row }) => (
        <div className="flex items-center gap-2">
          <Badge variant="outline" className="uppercase text-[10px]">
            {row.original.kind}
          </Badge>
          <span className="font-mono text-xs font-medium">{row.original.label}</span>
        </div>
      ),
    },
    {
      id: "rules",
      header: "Active Protections",
      enableSorting: false,
      cell: ({ row }) => {
        const p = row.original.policy;
        const active: string[] = [];
        if (p?.basic_auth) active.push(`Basic Auth (${p.basic_auth.username})`);
        if (p?.ip_allow?.length) active.push(`IP Allow (${p.ip_allow.length})`);
        if (p?.hmac) active.push(`HMAC (${p.hmac.header})`);
        return active.length > 0 ? (
          <div className="flex flex-wrap gap-1.5">
            {active.map((tag) => (
              <Badge key={tag} variant="secondary">
                {tag}
              </Badge>
            ))}
          </div>
        ) : (
          <span className="text-xs text-muted-foreground">Public (no edge rules)</span>
        );
      },
    },
    {
      id: "actions",
      header: "",
      enableSorting: false,
      cell: ({ row }) => (
        <div className="flex justify-end">
          <Button variant="outline" size="sm" onClick={() => openEditor(row.original)}>
            <SlidersHorizontalIcon size={15} />
            Configure
          </Button>
        </div>
      ),
    },
  ];

  return (
    <div className="space-y-6">
      <PageHeader
        title="Edge Policies"
        description="Attach Basic Auth, IP/CIDR allowlists, and webhook HMAC signature checks at the edge."
      />

      <DataTable
        data={rows}
        columns={columns}
        loading={loading}
        searchable
        searchPlaceholder="Filter targets..."
        getRowId={(r) => r.key}
        emptyState={
          <EmptyState
            icon={<ShieldCheckIcon size={22} weight="duotone" />}
            title="No routes to protect yet"
            description="Reserve a subdomain, custom domain, or TCP port first to configure edge policies."
          />
        }
      />

      <Sheet
        open={Boolean(editing)}
        onOpenChange={(open) => {
          if (!open) setEditing(null);
        }}
        title={editing ? `Policy · ${editing.label}` : "Edit Policy"}
        description="Enforced directly by telpora-edge before traffic reaches your local machine."
        size="md"
      >
        <Form onSubmit={handleSave} processing={saving} className="pb-6">
          <CidrInput
            name="ip_allow"
            label="IP / CIDR allowlist"
            hint="Leave empty to allow all source IPs."
            value={ipAllow}
            onChange={setIpAllow}
            optional
          />

          {editing?.kind !== "tcp" ? (
            <>
              <div className="space-y-3 rounded-2xl border border-border p-4">
                <SwitchInput
                  label="HTTP Basic Auth"
                  hint="Require username and password on incoming HTTP requests."
                  checked={basicEnabled}
                  onChange={setBasicEnabled}
                />
                {basicEnabled ? (
                  <div className="space-y-3 pt-2">
                    <TextInput
                      name="basic_user"
                      label="Username"
                      value={basicUser}
                      onChange={setBasicUser}
                      required
                    />
                    <PasswordInput
                      name="basic_pass"
                      label="Password"
                      placeholder={
                        existingPassHash
                          ? "Leave blank to keep existing password"
                          : "Enter password"
                      }
                      value={basicPass}
                      onChange={setBasicPass}
                    />
                  </div>
                ) : null}
              </div>

              <div className="space-y-3 rounded-2xl border border-border p-4">
                <SwitchInput
                  label="Webhook HMAC-SHA256"
                  hint="Verify signed webhook payloads at the edge."
                  checked={hmacEnabled}
                  onChange={setHmacEnabled}
                />
                {hmacEnabled ? (
                  <div className="space-y-3 pt-2">
                    <TextInput
                      name="hmac_header"
                      label="Signature header"
                      placeholder="X-Hub-Signature-256"
                      value={hmacHeader}
                      onChange={setHmacHeader}
                      required
                    />
                    <PasswordInput
                      name="hmac_secret"
                      label="Webhook secret"
                      value={hmacSecret}
                      onChange={setHmacSecret}
                      required
                    />
                    <TextInput
                      name="hmac_prefix"
                      label="Header prefix"
                      placeholder="sha256="
                      value={hmacPrefix}
                      onChange={setHmacPrefix}
                      optional
                    />
                  </div>
                ) : null}
              </div>
            </>
          ) : null}

          <div className="flex justify-end gap-2 pt-2">
            <Button
              type="button"
              variant="outline"
              onClick={() => setEditing(null)}
            >
              Cancel
            </Button>
            <SubmitButton loadingLabel="Saving...">Save Policy</SubmitButton>
          </div>
        </Form>
      </Sheet>
    </div>
  );
}
