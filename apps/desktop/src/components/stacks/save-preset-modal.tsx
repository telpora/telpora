import { useEffect, useState } from "react";
import type { PresetScope, StackPresetRecord } from "@telpora/shared";
import {
  Button,
  CodeInput,
  Modal,
  SelectInput,
  TextInput,
  TextareaInput,
  toast,
} from "@telpora/ui";
import { ipc } from "../../lib/ipc";

interface SavePresetModalProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  isCloudProfile: boolean;
  activeProfileName?: string | null;
  editing?: StackPresetRecord | null;
  initialDraft?: {
    slug?: string;
    name?: string;
    description?: string;
    category?: string;
    tags?: string[];
    toml?: string;
  } | null;
  onSaved: () => void;
}

const CATEGORIES = [
  { value: "fullstack", label: "Full-Stack" },
  { value: "webhooks", label: "Webhooks" },
  { value: "databases", label: "Databases & TCP" },
  { value: "ai", label: "AI & MCP" },
  { value: "static", label: "Static & SPA" },
  { value: "custom", label: "Custom" },
];

const DEFAULT_PRESET_TOML = `name = "my-preset"

[tunnels.web]
kind = "http"
target = "3000"
prevent_cors = true
env_key = "APP_URL"
`;

function toSlug(raw: string): string {
  return raw
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 80);
}

export function SavePresetModal({
  open,
  onOpenChange,
  isCloudProfile,
  activeProfileName,
  editing,
  initialDraft,
  onSaved,
}: SavePresetModalProps) {
  const [scope, setScope] = useState<PresetScope>("local");
  const [name, setName] = useState("");
  const [slug, setSlug] = useState("");
  const [description, setDescription] = useState("");
  const [category, setCategory] = useState("custom");
  const [tagsRaw, setTagsRaw] = useState("");
  const [toml, setToml] = useState(DEFAULT_PRESET_TOML);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setError(null);
    if (editing) {
      setScope(editing.scope === "workspace" ? "workspace" : "local");
      setName(editing.name);
      setSlug(editing.slug);
      setDescription(editing.description);
      setCategory(editing.category || "custom");
      setTagsRaw(editing.tags.join(", "));
      setToml(editing.toml);
    } else {
      const seedName = initialDraft?.name ?? "";
      setScope("local");
      setName(seedName);
      setSlug(initialDraft?.slug ?? toSlug(seedName));
      setDescription(initialDraft?.description ?? "");
      setCategory(initialDraft?.category ?? "custom");
      setTagsRaw((initialDraft?.tags ?? []).join(", "));
      setToml(initialDraft?.toml ?? DEFAULT_PRESET_TOML);
    }
  }, [open, editing, initialDraft]);

  const handleSave = async () => {
    setError(null);
    const cleanSlug = toSlug(slug || name);
    if (!cleanSlug) {
      setError("Please enter a valid slug.");
      return;
    }
    if (!name.trim()) {
      setError("Please enter a display name.");
      return;
    }

    setSaving(true);
    try {
      const tags = tagsRaw
        .split(",")
        .map((t) => t.trim().toLowerCase())
        .filter(Boolean);
      await ipc.savePreset({
        id: editing?.id ?? null,
        scope,
        slug: cleanSlug,
        name: name.trim(),
        description: description.trim(),
        category,
        tags,
        toml,
        profile: activeProfileName ?? null,
      });
      toast.success(
        scope === "workspace"
          ? `Saved team preset "${cleanSlug}" to workspace`
          : `Saved local preset "${cleanSlug}"`,
      );
      onSaved();
      onOpenChange(false);
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open={open}
      onOpenChange={onOpenChange}
      title={editing ? `Edit Preset: ${editing.slug}` : "Save Stack Preset"}
      description="Reusable templates appear in Desktop & CLI. Never include literal passwords or tokens — use ${ENV_VAR} placeholders."
      size="lg"
    >
      <div className="space-y-4">
        {error && (
          <div className="rounded-xl border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive">
            {error}
          </div>
        )}

        <div className="grid gap-3 sm:grid-cols-2">
          <TextInput
            label="Display Name"
            required
            value={name}
            onChange={(v) => {
              setName(v);
              if (!editing && !slug) setSlug(toSlug(v));
            }}
            placeholder="My Full-Stack Setup"
          />
          <TextInput
            label="Slug"
            required
            value={slug}
            onChange={setSlug}
            placeholder="my-fullstack-setup"
            hint="Used by `telpora init --preset <slug>`."
          />
        </div>

        <TextareaInput
          label="Description"
          value={description}
          onChange={setDescription}
          rows={2}
          placeholder="Short description of what local services this preset exposes."
        />

        <div className="grid gap-3 sm:grid-cols-3">
          <SelectInput
            label="Save Scope"
            value={scope}
            onChange={(v) => setScope(v as PresetScope)}
            disabled={Boolean(editing)}
            options={
              isCloudProfile
                ? [
                    { value: "local", label: "Local (This Machine)" },
                    { value: "workspace", label: "Cloud Workspace (Team)" },
                  ]
                : [{ value: "local", label: "Local (This Machine)" }]
            }
          />
          <SelectInput
            label="Category"
            value={category}
            onChange={setCategory}
            options={CATEGORIES}
          />
          <TextInput
            label="Tags"
            optional
            value={tagsRaw}
            onChange={setTagsRaw}
            placeholder="nextjs, api, stripe"
          />
        </div>

        <CodeInput
          label="Stack TOML"
          language="toml"
          value={toml}
          onChange={setToml}
          minHeight="200px"
          maxHeight="300px"
          hint="Plaintext secrets in basic_auth / bearer_token / verify_webhook are rejected; use ${ENV_VAR}."
        />

        <div className="flex justify-end gap-2 pt-1">
          <Button variant="outline" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button disabled={saving} onClick={() => void handleSave()}>
            {saving ? "Saving…" : editing ? "Save Changes" : "Save Preset"}
          </Button>
        </div>
      </div>
    </Modal>
  );
}
