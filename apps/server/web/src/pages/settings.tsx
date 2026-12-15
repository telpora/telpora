import * as React from "react";
import type { ServerSettings } from "@telpora/shared";
import { GearSixIcon, ShieldCheckIcon } from "@phosphor-icons/react";
import {
  Form,
  KeyValueList,
  NumberInput,
  PageHeader,
  SectionCard,
  SettingsSkeleton,
  SplitLayout,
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
  const [loading, setLoading] = React.useState(true);
  const [baseDomain, setBaseDomain] = React.useState("");
  const [ephemeralSlots, setEphemeralSlots] = React.useState<number | "">(16);
  const [saving, setSaving] = React.useState(false);

  const load = React.useCallback(async () => {
    setLoading(true);
    try {
      const data = await api.getSettings();
      setSettings(data);
      setBaseDomain(data.base_domain);
      setEphemeralSlots(data.ephemeral_slots);
    } catch (err) {
      toast.error(err instanceof PanelApiError ? err.message : "Failed to load settings.");
    } finally {
      setLoading(false);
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
        description="Base tunnel domain, temporary subdomains, and HTTPS & proxy configuration."
      />

      {loading ? (
        <SettingsSkeleton />
      ) : (
        <SplitLayout
          asideWidth="md"
          aside={
            <SectionCard
              icon={<ShieldCheckIcon weight="duotone" />}
              iconTone="info"
              title="HTTPS & Proxy"
              description="Configured at startup via server.toml or environment variables."
            >
              {settings ? (
                <KeyValueList
                  variant="nested"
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
                          : "None (direct connections)",
                      mono: settings.proxy_cidrs.length > 0,
                    },
                  ]}
                />
              ) : null}
            </SectionCard>
          }
        >
          <SectionCard
            icon={<GearSixIcon weight="duotone" />}
            title="Tunnel Domain & Temporary Subdomains"
            description="Changes take effect immediately for newly connected tunnels."
          >
            <Form onSubmit={handleSave} processing={saving}>
              <TextInput
                name="base_domain"
                label="Base tunnel domain"
                hint="Wildcard DNS (*.domain) should point to this server's public IP."
                value={baseDomain}
                onChange={setBaseDomain}
                required
              />
              <NumberInput
                name="ephemeral_slots"
                label="Temporary subdomain slots"
                hint="Reuses a fixed pool of temporary subdomains to avoid SSL rate limits."
                min={1}
                max={500}
                value={ephemeralSlots}
                onChange={setEphemeralSlots}
                required
              />
              <div className="flex justify-end pt-1">
                <SubmitButton loadingLabel="Saving…">Save Settings</SubmitButton>
              </div>
            </Form>
          </SectionCard>
        </SplitLayout>
      )}
    </div>
  );
}
