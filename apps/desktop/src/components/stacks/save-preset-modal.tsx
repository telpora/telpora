import { useCallback, useEffect, useState } from "react";
import {
  STACK_TOML_SCHEMA,
  type PresetScope,
  type StackPresetRecord,
} from "@telpora/shared";
import {
  AlertBanner,
  Button,
  CodeInput,
  Modal,
  SelectInput,
  TagInput,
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
  const [tags, setTags] = useState<string[]>([]);
  const [toml, setToml] = useState(DEFAULT_PRESET_TOML);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const lintPresetToml = useCallback((raw: string) => ipc.validateToml("preset", raw), []);

  useEffect(() => {
    if (!open) return;
    setError(null);
    if (editing) {
      setScope(editing.scope === "workspace" ? "workspace" : "local");
      setName(editing.name);
      setSlug(editing.slug);
      setDescription(editing.description);
      setCategory(editing.category || "custom");
      setTags(editing.tags);
      setToml(editing.toml);
    } else {
      const seedName = initialDraft?.name ?? "";
      setScope("local");
      setName(seedName);
      setSlug(initialDraft?.slug ?? toSlug(seedName));
      setDescription(initialDraft?.description ?? "");
      setCategory(initialDraft?.category ?? "custom");
      setTags(initialDraft?.tags ?? []);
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

    const freshDiags = await ipc.validateToml("preset", toml);
    const firstErr = freshDiags.find((d) => d.severity === "error");
    if (firstErr) {
      setError(
        `Line ${firstErr.line}:${firstErr.column} — ${firstErr.message}${firstErr.hint ? ` (${firstErr.hint})` : ""}`,
      );
      return;
    }

    setSaving(true);
    try {
      const cleanTags = tags.map((t) => t.trim().toLowerCase()).filter(Boolean);
      await ipc.savePreset({
        id: editing?.id ?? null,
        scope,
        slug: cleanSlug,
        name: name.trim(),
        description: description.trim(),
        category,
        tags: cleanTags,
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
      footer={
        <div className="flex w-full justify-end gap-2">
          <Button variant="ghost" size="sm" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button size="sm" disabled={saving} onClick={() => void handleSave()}>
            {saving ? "Saving…" : editing ? "Save Changes" : "Save Preset"}
          </Button>
        </div>
      }
    >
      <div className="space-y-4">
        {error ? <AlertBanner variant="destructive" title={error} /> : null}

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
            hint={
              <>
                Used by <code className="font-mono text-[11px]">telpora init --preset &lt;slug&gt;</code>
              </>
            }
          />
        </div>

        <TextareaInput
          label="Description"
          optional
          value={description}
          onChange={setDescription}
          rows={2}
          placeholder="Short description of what local services this preset exposes."
        />

        <div className="grid gap-3 sm:grid-cols-2">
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
        </div>

        <TagInput
          label="Tags"
          optional
          value={tags}
          onChange={setTags}
          placeholder="nextjs, api, stripe"
        />

        <CodeInput
          label="Stack TOML"
          language="toml"
          value={toml}
          onChange={setToml}
          tomlSchema={STACK_TOML_SCHEMA}
          onLint={lintPresetToml}
          minHeight="190px"
          maxHeight="280px"
          hint="Hardcoded passwords, tokens, and webhook secrets aren't allowed; use ${ENV_VAR} instead."
        />
      </div>
    </Modal>
  );
}
