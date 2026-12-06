import * as React from "react";
import {
  CheckCircleIcon,
  PlusIcon,
  TrashIcon,
  UserSwitchIcon,
} from "@phosphor-icons/react";
import {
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
  Form,
  KeyValueList,
  Modal,
  PageHeader,
  SelectInput,
  StatusBadge,
  SubmitButton,
  TextInput,
  toast,
  type DataTableColumn,
} from "@telpora/ui";
import {
  deleteProfile,
  saveProfile,
  type Edition,
  type ProfileRecord,
  type ProfileSnapshot,
} from "../lib/ipc";

interface ProfilesPageProps {
  profiles: ProfileRecord[];
  snapshot: ProfileSnapshot;
  onSelectProfile: (name: string) => Promise<void>;
  onRefresh: () => Promise<void>;
}

const EDITION_OPTIONS = [
  { value: "cloud", label: "Telpora Cloud (SaaS)" },
  { value: "server", label: "Self-Hosted Server (AGPL)" },
];

export function ProfilesPage({
  profiles,
  snapshot,
  onSelectProfile,
  onRefresh,
}: ProfilesPageProps) {
  const [createOpen, setCreateOpen] = React.useState(false);
  const [deleting, setDeleting] = React.useState<ProfileRecord | null>(null);
  const [saving, setSaving] = React.useState(false);

  const [name, setName] = React.useState("");
  const [serverUrl, setServerUrl] = React.useState("");
  const [edition, setEdition] = React.useState<Edition>("server");
  const [workspaceId, setWorkspaceId] = React.useState("");
  const [errors, setErrors] = React.useState<Record<string, string | undefined>>({});

  const handleCreate = async () => {
    const nextErrors: Record<string, string | undefined> = {};
    if (!name.trim()) nextErrors.name = "Profile name is required.";
    if (!serverUrl.trim().startsWith("http")) {
      nextErrors.server_url = "Enter a valid https:// or http:// server URL.";
    }
    if (Object.keys(nextErrors).length > 0) {
      setErrors(nextErrors);
      return;
    }

    setErrors({});
    setSaving(true);
    try {
      await saveProfile({
        name: name.trim(),
        server_url: serverUrl.trim(),
        edition,
        workspace_id: edition === "cloud" ? workspaceId.trim() || null : null,
        default_region: edition === "cloud" ? "auto" : null,
      });
      toast.success(`Saved profile "${name.trim().toLowerCase()}"`);
      setCreateOpen(false);
      setName("");
      setServerUrl("");
      setWorkspaceId("");
      await onRefresh();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to save profile");
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async () => {
    if (!deleting) return;
    setSaving(true);
    try {
      await deleteProfile(deleting.name);
      toast.success(`Removed profile "${deleting.name}"`);
      setDeleting(null);
      await onRefresh();
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Failed to delete profile");
    } finally {
      setSaving(false);
    }
  };

  const columns: DataTableColumn<ProfileRecord>[] = [
    {
      accessorKey: "name",
      header: "Profile",
      cell: ({ row }) => {
        const active = row.original.name === snapshot.profile.name;
        return (
          <div className="flex items-center gap-2">
            <span className="font-mono text-xs font-semibold text-foreground">
              {row.original.name}
            </span>
            {active ? <StatusBadge status="active" label="Active" /> : null}
          </div>
        );
      },
    },
    {
      accessorKey: "edition",
      header: "Edition",
      cell: ({ row }) => (
        <Badge variant="secondary" className="capitalize">
          {row.original.edition}
        </Badge>
      ),
    },
    {
      accessorKey: "server_url",
      header: "Bound Server URL",
      cell: ({ row }) => (
        <span className="font-mono text-xs text-muted-foreground">
          {row.original.server_url}
        </span>
      ),
    },
    {
      accessorKey: "token_ref",
      header: "Keychain Slot",
      cell: ({ row }) => (
        <span className="font-mono text-xs text-muted-foreground">
          {row.original.token_ref}
        </span>
      ),
    },
    {
      id: "actions",
      header: "",
      cell: ({ row }) => {
        const active = row.original.name === snapshot.profile.name;
        return (
          <div className="flex justify-end gap-1.5">
            {!active ? (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void onSelectProfile(row.original.name)}
              >
                <CheckCircleIcon size={15} />
                Switch
              </Button>
            ) : null}
            <Button
              variant="ghost"
              size="sm"
              disabled={profiles.length <= 1}
              onClick={() => setDeleting(row.original)}
            >
              <TrashIcon size={15} />
            </Button>
          </div>
        );
      },
    },
  ];

  return (
    <div className="space-y-6">
      <PageHeader
        eyebrow="~/.config/telpora/profiles.toml"
        title="Profiles & Discovery"
        description="Tokens are strictly bound to their profile's server URL and stored in your OS Keychain. Switching profiles dynamically adapts Desktop capabilities."
        actions={
          <Button onClick={() => setCreateOpen(true)}>
            <PlusIcon size={16} />
            Add Profile
          </Button>
        }
      />

      <DataTable
        data={profiles}
        columns={columns}
        emptyState={
          <EmptyState
            icon={<UserSwitchIcon size={22} weight="duotone" />}
            title="No profiles configured"
            description="Add a Telpora Cloud or self-hosted server profile."
          />
        }
      />

      <Card>
        <CardHeader>
          <CardTitle className="text-sm">
            Active Profile Capabilities ({snapshot.profile.name})
          </CardTitle>
          <CardDescription>
            Resolved from GET /api/v1/capabilities and GET /api/v1/whoami. Cloud-only tabs are hidden automatically on self-hosted server profiles.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <KeyValueList
            items={[
              { label: "Edition", value: snapshot.capabilities.edition },
              { label: "Plan", value: snapshot.whoami.plan },
              { label: "Workspace", value: snapshot.whoami.workspace_name },
              { label: "Token Prefix", value: snapshot.whoami.token_prefix, mono: true },
              {
                label: "Features",
                value: snapshot.capabilities.features.join(", "),
                mono: true,
              },
              {
                label: "Scopes",
                value: snapshot.whoami.scopes.join(", "),
                mono: true,
              },
            ]}
          />
        </CardContent>
      </Card>

      <Modal
        open={createOpen}
        onOpenChange={setCreateOpen}
        title="Add Profile"
        description="Bind a new Telpora Cloud workspace or self-hosted server instance."
      >
        <Form onSubmit={() => void handleCreate()} errors={errors} processing={saving}>
          <TextInput
            name="name"
            label="Profile Name"
            placeholder="staging"
            value={name}
            onChange={setName}
            required
          />
          <SelectInput
            name="edition"
            label="Server Edition"
            value={edition}
            onChange={(v) => setEdition(v as Edition)}
            options={EDITION_OPTIONS}
          />
          <TextInput
            name="server_url"
            label="Server URL"
            placeholder={
              edition === "cloud"
                ? "https://api.telpora.com"
                : "https://tunnel.yourdomain.com"
            }
            value={serverUrl}
            onChange={setServerUrl}
            required
          />
          {edition === "cloud" ? (
            <TextInput
              name="workspace_id"
              label="Workspace ID"
              optional
              placeholder="ws_team_acme"
              value={workspaceId}
              onChange={setWorkspaceId}
            />
          ) : null}
          <div className="flex justify-end gap-2 pt-2">
            <Button
              type="button"
              variant="outline"
              onClick={() => setCreateOpen(false)}
            >
              Cancel
            </Button>
            <SubmitButton>Save Profile</SubmitButton>
          </div>
        </Form>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleting)}
        onOpenChange={(open) => {
          if (!open) setDeleting(null);
        }}
        title="Delete profile?"
        description={
          deleting
            ? `Remove "${deleting.name}" (${deleting.server_url}) from profiles.toml.`
            : undefined
        }
        confirmLabel="Delete Profile"
        loading={saving}
        onConfirm={handleDelete}
      />
    </div>
  );
}
