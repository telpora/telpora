import * as React from "react";
import type { ServerSettings } from "@telpora/shared";
import {
  AlertBanner,
  Form,
  KeyValueList,
  NumberInput,
  PageHeader,
  StatusBadge,
  SubmitButton,
  TextInput,
  toast,
} from "@telpora/ui";
import { api, PanelApiError } from "../api";

export interface SettingsPageProps {
  onBaseDomainChanged?: (domain: string) => void;
}

export function SettingsPage({ onBaseDomainChanged }: SettingsPageProps) {
  const [settings, setSettings] = React.useState<ServerSettings | null>(null);
  const [baseDomain, setBaseDomain] = React.useState("");
  const [ephemeralSlots, setEphemeralSlots] = React.useState<number | "">(16);
  const [saving, setSaving] = React.useState(false);

  const load = React.useCallback(async () => {
    try {
      const data = await api.getSettings();
      setSettings(data);
      setBaseDomain(data.base_domain);
      setEphemeralSlots(data.ephemeral_slots);
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to load settings.");
    }
  }, []);

  React.useEffect(() => {
    void load();
  }, [load]);

  const handleSave = async () => {
    if (!baseDomain.trim()) return;
    setSaving(true);
    try {
      const updated = await api.updateSettings({
        base_domain: baseDomain.trim().toLowerCase(),
        ephemeral_slots:
          typeof ephemeralSlots === "number" ? ephemeralSlots : undefined,
      });
      setSettings(updated);
      onBaseDomainChanged?.(updated.base_domain);
      toast.success("Settings saved.");
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to save settings.");
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="space-y-6">
      <PageHeader
        title="Server Settings"
        description="Base tunnel domain, ephemeral subdomain slot pool, and active TLS runtime."
      />

      {settings ? (
        <KeyValueList
          items={[
            {
              label: "TLS Mode",
              value: <StatusBadge status="info" label={settings.tls_mode} />,
            },
            {
              label: "Base Domain",
              value: settings.base_domain,
              copyValue: settings.base_domain,
              mono: true,
            },
            {
              label: "Trusted Proxy CIDRs",
              value:
                settings.proxy_cidrs.length > 0
                  ? settings.proxy_cidrs.join(", ")
                  : "None (direct peer IP)",
              mono: settings.proxy_cidrs.length > 0,
            },
          ]}
        />
      ) : null}

      <div className="rounded-2xl border border-border bg-card p-6">
        <Form onSubmit={handleSave} processing={saving} className="max-w-lg">
          <TextInput
            name="base_domain"
            label="Base tunnel domain"
            hint="Wildcard DNS (*.domain) should point to this server."
            value={baseDomain}
            onChange={setBaseDomain}
            required
          />
          <NumberInput
            name="ephemeral_slots"
            label="Reusable ephemeral subdomain slots"
            hint="Limits ACME certificate churn (t1..tN) under Let's Encrypt rate limits."
            min={1}
            max={500}
            value={ephemeralSlots}
            onChange={setEphemeralSlots}
            required
          />
          <div>
            <SubmitButton loadingLabel="Saving...">Save Settings</SubmitButton>
          </div>
        </Form>
      </div>

      <AlertBanner
        variant="info"
        title="TLS mode & proxy CIDRs"
        description="TLS mode (`auto`, `manual`, `proxy`) and trusted proxy CIDRs are configured via `server.toml` or `TELPORA_TLS_MODE` at startup."
      />
    </div>
  );
}
