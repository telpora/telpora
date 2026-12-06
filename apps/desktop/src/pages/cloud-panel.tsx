import { CloudIcon } from "@phosphor-icons/react";
import { EmptyState, KeyValueList, PageHeader, StatusBadge } from "@telpora/ui";
import type { ProfileSnapshot } from "../lib/ipc";

export type CloudSectionId = "regions" | "inbox" | "fanout" | "teams" | "billing";

interface CloudPanelPageProps {
  section: CloudSectionId;
  snapshot: ProfileSnapshot;
}

const SECTION_META: Record<
  CloudSectionId,
  { title: string; description: string; feature: string }
> = {
  regions: {
    title: "Edge Regions",
    description: "Dynamic edge region selection with parallel RTT probing and manual pinning on Pro+.",
    feature: "regions",
  },
  inbox: {
    title: "Cloud Inbox",
    description: "Offline webhook capture and replay backed by your Telpora Cloud workspace.",
    feature: "inbox",
  },
  fanout: {
    title: "Webhook Fan-Out",
    description: "Route incoming webhooks across multiple local or remote destinations.",
    feature: "fanout",
  },
  teams: {
    title: "Team & Access",
    description: "Manage workspace members, roles, and scoped CI/MCP tokens.",
    feature: "teams",
  },
  billing: {
    title: "Billing & Plan",
    description: "Inspect workspace entitlements, usage quotas, and subscription status.",
    feature: "billing",
  },
};

export function CloudPanelPage({ section, snapshot }: CloudPanelPageProps) {
  const meta = SECTION_META[section];
  const enabled = snapshot.capabilities.features.includes(meta.feature);

  return (
    <div className="space-y-6">
      <PageHeader
        eyebrow={`Telpora Cloud · ${snapshot.whoami.workspace_name}`}
        title={meta.title}
        description={meta.description}
        actions={
          <StatusBadge
            status={enabled ? "info" : "inactive"}
            label={enabled ? `Plan: ${snapshot.whoami.plan}` : "Unavailable"}
          />
        }
      />

      <EmptyState
        icon={<CloudIcon size={22} weight="duotone" />}
        title={`${meta.title} synced with ${snapshot.profile.server_url}`}
        description="This Cloud capability is enabled by GET /api/v1/capabilities and automatically hidden when switching to a self-hosted server profile."
      />

      <KeyValueList
        items={[
          { label: "Profile", value: snapshot.profile.name, mono: true },
          { label: "Workspace", value: snapshot.whoami.workspace_name },
          { label: "Plan", value: snapshot.whoami.plan },
          { label: "Feature Flag", value: meta.feature, mono: true },
        ]}
      />
    </div>
  );
}
