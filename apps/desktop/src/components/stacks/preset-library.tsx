import { useMemo, useState } from "react";
import {
  ArrowsClockwiseIcon,
  CopySimpleIcon,
  PencilSimpleIcon,
  PlusIcon,
  RocketLaunchIcon,
  StarIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { StackPresetRecord } from "@telpora/shared";
import {
  Badge,
  Button,
  ConfirmDialog,
  EmptyState,
  FeatureIllustration,
  FilterGroup,
  ResourceList,
  ResourceRow,
  SearchInput,
  SectionCard,
  SegmentedControl,
  ViewToggle,
} from "@telpora/ui";

interface PresetLibraryProps {
  presets: StackPresetRecord[];
  refreshing: boolean;
  onRefresh: () => void;
  onUsePreset: (preset: StackPresetRecord) => void;
  onCreatePreset: () => void;
  onDuplicatePreset: (preset: StackPresetRecord) => void;
  onEditPreset: (preset: StackPresetRecord) => void;
  onDeletePreset: (preset: StackPresetRecord) => void;
}

type ScopeFilter = "all" | "system" | "workspace" | "local";

/** Lightweight TOML section extractor for service badges on preset cards. */
function summarizeServices(toml: string): Array<{ key: string; target: string; kind: string }> {
  const out: Array<{ key: string; target: string; kind: string }> = [];
  let current: { key: string; target: string; kind: string } | null = null;
  for (const raw of toml.split(/\r?\n/)) {
    const line = raw.trim();
    const sec = /^\[tunnels\.([A-Za-z0-9_-]+)\]$/.exec(line);
    if (sec) {
      if (current) out.push(current);
      current = { key: sec[1], target: "", kind: "http" };
      continue;
    }
    if (line.startsWith("[")) {
      continue;
    }
    if (!current) continue;
    const kindMatch = /^kind\s*=\s*"([^"]+)"/.exec(line);
    if (kindMatch) current.kind = kindMatch[1];
    const targetMatch = /^target\s*=\s*"([^"]+)"/.exec(line);
    if (targetMatch) current.target = targetMatch[1];
  }
  if (current) out.push(current);
  return out;
}

export function PresetLibrary({
  presets,
  refreshing,
  onRefresh,
  onUsePreset,
  onCreatePreset,
  onDuplicatePreset,
  onEditPreset,
  onDeletePreset,
}: PresetLibraryProps) {
  const [scope, setScope] = useState<ScopeFilter>("all");
  const [category, setCategory] = useState("all");
  const [search, setSearch] = useState("");
  const [view, setView] = useState<"grid" | "list">("grid");
  const [deleteTarget, setDeleteTarget] = useState<StackPresetRecord | null>(null);

  const scoped = useMemo(() => {
    if (scope === "all") return presets;
    return presets.filter((p) => p.scope === scope);
  }, [presets, scope]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return scoped.filter((p) => {
      if (category !== "all" && p.category !== category) return false;
      if (!q) return true;
      return `${p.name} ${p.slug} ${p.description} ${p.category} ${p.tags.join(" ")}`
        .toLowerCase()
        .includes(q);
    });
  }, [scoped, category, search]);

  const categoryItems = useMemo(() => {
    const countCat = (c: string) => scoped.filter((p) => p.category === c).length;
    return [
      { id: "all", label: "All Categories", count: scoped.length },
      { id: "fullstack", label: "Full-Stack", count: countCat("fullstack") },
      { id: "webhooks", label: "Webhooks", count: countCat("webhooks") },
      { id: "databases", label: "Databases", count: countCat("databases") },
      { id: "ai", label: "AI", count: countCat("ai") },
      { id: "static", label: "Static", count: countCat("static") },
      { id: "custom", label: "Custom", count: countCat("custom") },
    ].filter((item) => item.id === "all" || item.count > 0);
  }, [scoped]);

  return (
    <div className="space-y-4">
      {/* Toolbar: Scope SegmentedControl + Search + ViewToggle + Sync/Create */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <SegmentedControl<ScopeFilter>
          size="sm"
          ariaLabel="Filter presets by scope"
          value={scope}
          onValueChange={setScope}
          options={[
            { value: "all", label: "All" },
            { value: "system", label: "Official" },
            { value: "workspace", label: "Workspace" },
            { value: "local", label: "My Presets" },
          ]}
        />

        <div className="flex flex-wrap items-center gap-2">
          <SearchInput
            value={search}
            onChange={setSearch}
            placeholder="Search presets…"
            wrapperClassName="w-56"
            className="h-9 text-xs"
          />
          <ViewToggle value={view} onValueChange={setView} />
          <Button size="sm" variant="outline" disabled={refreshing} onClick={onRefresh}>
            <ArrowsClockwiseIcon
              size={14}
              className={refreshing ? "animate-spin" : undefined}
            />
            Sync
          </Button>
          <Button size="sm" onClick={onCreatePreset}>
            <PlusIcon size={14} />
            New Preset
          </Button>
        </div>
      </div>

      {/* Category Pills */}
      {categoryItems.length > 1 ? (
        <FilterGroup
          ariaLabel="Filter stack presets by category"
          value={category}
          onValueChange={setCategory}
          items={categoryItems}
        />
      ) : null}

      {filtered.length === 0 ? (
        <EmptyState
          illustration={
            presets.length === 0 ? <FeatureIllustration name="stacks" size="md" /> : undefined
          }
          title="No presets match your filter"
          description="Create a reusable Local or Workspace preset, or clear your search filter to browse official templates."
          action={
            <Button size="sm" onClick={onCreatePreset}>
              <PlusIcon size={14} />
              Create Preset
            </Button>
          }
        />
      ) : view === "list" ? (
        <ResourceList>
          {filtered.map((preset) => {
            const services = summarizeServices(preset.toml);
            const scopeLabel =
              preset.scope === "system"
                ? "Official"
                : preset.scope === "workspace"
                  ? "Workspace"
                  : "Local";
            return (
              <ResourceRow
                key={`${preset.scope}:${preset.id}`}
                title={
                  <>
                    <span className="truncate">{preset.name}</span>
                    <Badge
                      variant={preset.scope === "workspace" ? "secondary" : "outline"}
                      className="text-[10.5px]"
                    >
                      {scopeLabel}
                    </Badge>
                    {preset.is_featured ? (
                      <StarIcon
                        size={13}
                        weight="fill"
                        className="shrink-0 text-foreground dark:text-brand-accent"
                      />
                    ) : null}
                  </>
                }
                subtitle={
                  <span className="truncate">
                    {preset.description || `${preset.slug} · ${preset.category}`}
                  </span>
                }
                meta={
                  <div className="flex flex-wrap items-center gap-1">
                    {services.slice(0, 3).map((svc) => (
                      <span
                        key={svc.key}
                        className="rounded-md bg-surface-recessed px-2 py-0.5 font-mono text-[10.5px] text-text-secondary"
                      >
                        {svc.key}
                        {svc.target ? `:${svc.target}` : ""}
                      </span>
                    ))}
                  </div>
                }
                actions={
                  <div className="flex items-center gap-1">
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      title="Duplicate & customize"
                      onClick={() => onDuplicatePreset(preset)}
                    >
                      <CopySimpleIcon size={14} />
                    </Button>
                    {!preset.read_only ? (
                      <>
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          title="Edit preset"
                          onClick={() => onEditPreset(preset)}
                        >
                          <PencilSimpleIcon size={14} />
                        </Button>
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          title="Delete preset"
                          className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                          onClick={() => setDeleteTarget(preset)}
                        >
                          <TrashIcon size={14} />
                        </Button>
                      </>
                    ) : null}
                    <Button size="xs" onClick={() => onUsePreset(preset)}>
                      <RocketLaunchIcon size={13} />
                      Use
                    </Button>
                  </div>
                }
              />
            );
          })}
        </ResourceList>
      ) : (
        <div className="grid gap-4 md:grid-cols-2">
          {filtered.map((preset) => {
            const services = summarizeServices(preset.toml);
            const scopeLabel =
              preset.scope === "system"
                ? "Official"
                : preset.scope === "workspace"
                  ? "Workspace"
                  : "Local";

            return (
              <SectionCard
                key={`${preset.scope}:${preset.id}`}
                className="flex flex-col justify-between transition-colors hover:bg-surface-hover"
                bodyClassName="flex flex-1 flex-col justify-between gap-4"
                footer={
                  <>
                    <div className="flex flex-wrap gap-1.5">
                      {preset.tags.slice(0, 3).map((tag) => (
                        <span
                          key={tag}
                          className="font-mono text-[10.5px] text-text-muted"
                        >
                          #{tag}
                        </span>
                      ))}
                    </div>
                    <Button size="xs" onClick={() => onUsePreset(preset)}>
                      <RocketLaunchIcon size={13} />
                      Use as Stack
                    </Button>
                  </>
                }
              >
                <div className="space-y-3">
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <h3 className="truncate text-[14px] font-semibold tracking-tight text-text-heading">
                          {preset.name}
                        </h3>
                        <Badge
                          variant={preset.scope === "workspace" ? "secondary" : "outline"}
                          className="text-[10px]"
                        >
                          {scopeLabel}
                        </Badge>
                        {preset.is_featured ? (
                          <StarIcon
                            size={13}
                            weight="fill"
                            className="shrink-0 text-foreground dark:text-brand-accent"
                          />
                        ) : null}
                      </div>
                      <p className="mt-0.5 text-[11px] text-text-muted">
                        {preset.category}
                      </p>
                    </div>

                    <div className="flex shrink-0 items-center gap-0.5">
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        title="Duplicate & customize"
                        onClick={() => onDuplicatePreset(preset)}
                      >
                        <CopySimpleIcon size={14} />
                      </Button>
                      {!preset.read_only ? (
                        <>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            title="Edit preset"
                            onClick={() => onEditPreset(preset)}
                          >
                            <PencilSimpleIcon size={14} />
                          </Button>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            title="Delete preset"
                            className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                            onClick={() => setDeleteTarget(preset)}
                          >
                            <TrashIcon size={14} />
                          </Button>
                        </>
                      ) : null}
                    </div>
                  </div>

                  {preset.description ? (
                    <p className="text-xs leading-relaxed text-text-secondary">
                      {preset.description}
                    </p>
                  ) : null}

                  {services.length > 0 ? (
                    <div className="flex flex-wrap gap-1.5">
                      {services.map((svc) => (
                        <span
                          key={svc.key}
                          className="inline-flex items-center gap-1.5 rounded-lg bg-card-nested px-2.5 py-1 font-mono text-[11px] text-text-secondary"
                        >
                          <span className="font-semibold text-text-heading">{svc.key}</span>
                          <span className="text-[10px] uppercase text-text-hint">{svc.kind}</span>
                          {svc.target ? <span>{svc.target}</span> : null}
                        </span>
                      ))}
                    </div>
                  ) : null}
                </div>
              </SectionCard>
            );
          })}
        </div>
      )}

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
        title="Delete stack preset?"
        description={
          deleteTarget
            ? `"${deleteTarget.name}" (${deleteTarget.slug}) will be removed from your ${deleteTarget.scope === "workspace" ? "Cloud Workspace" : "local"} preset library.`
            : ""
        }
        confirmLabel="Delete Preset"
        variant="destructive"
        onConfirm={() => {
          if (deleteTarget) {
            const target = deleteTarget;
            setDeleteTarget(null);
            onDeletePreset(target);
          }
        }}
      />
    </div>
  );
}
