import { useMemo, useState } from "react";
import {
  ArrowsClockwiseIcon,
  CopySimpleIcon,
  MagnifyingGlassIcon,
  PencilSimpleIcon,
  PlusIcon,
  RocketLaunchIcon,
  StackIcon,
  StarIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { StackPresetRecord } from "@telpora/shared";
import {
  Badge,
  Button,
  Card,
  CardContent,
  ConfirmDialog,
  EmptyState,
  FilterGroup,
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
  const [scopeFilter, setScopeFilter] = useState("all");
  const [search, setSearch] = useState("");
  const [deleteTarget, setDeleteTarget] = useState<StackPresetRecord | null>(null);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return presets.filter((p) => {
      if (scopeFilter === "official" && p.scope !== "system") return false;
      if (scopeFilter === "workspace" && p.scope !== "workspace") return false;
      if (scopeFilter === "local" && p.scope !== "local") return false;
      if (
        !["all", "official", "workspace", "local"].includes(scopeFilter) &&
        p.category !== scopeFilter
      ) {
        return false;
      }
      if (!q) return true;
      return `${p.name} ${p.slug} ${p.description} ${p.category} ${p.tags.join(" ")}`
        .toLowerCase()
        .includes(q);
    });
  }, [presets, scopeFilter, search]);

  const filterItems = useMemo(() => {
    const countScope = (s: string) => presets.filter((p) => p.scope === s).length;
    const countCat = (c: string) => presets.filter((p) => p.category === c).length;
    return [
      { id: "all", label: "All", count: presets.length },
      { id: "official", label: "Official", count: countScope("system") },
      { id: "workspace", label: "Workspace", count: countScope("workspace") },
      { id: "local", label: "My Presets", count: countScope("local") },
      { id: "fullstack", label: "Full-Stack", count: countCat("fullstack") },
      { id: "webhooks", label: "Webhooks", count: countCat("webhooks") },
      { id: "databases", label: "Databases", count: countCat("databases") },
      { id: "ai", label: "AI", count: countCat("ai") },
      { id: "static", label: "Static", count: countCat("static") },
    ];
  }, [presets]);

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <FilterGroup
          ariaLabel="Filter stack presets"
          value={scopeFilter}
          onValueChange={setScopeFilter}
          items={filterItems}
        />

        <div className="flex items-center gap-2">
          <div className="relative w-56">
            <MagnifyingGlassIcon className="pointer-events-none absolute top-1/2 left-3 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Search presets…"
              className="h-8 w-full rounded-full border border-border/80 bg-background/70 pr-3 pl-8 text-xs text-foreground placeholder:text-muted-foreground focus:border-ring focus:outline-none dark:border-white/12"
            />
          </div>
          <Button size="sm" variant="outline" disabled={refreshing} onClick={onRefresh}>
            <ArrowsClockwiseIcon
              className={refreshing ? "size-3.5 animate-spin" : "size-3.5"}
            />
            Sync
          </Button>
          <Button size="sm" onClick={onCreatePreset}>
            <PlusIcon className="size-3.5" />
            New Preset
          </Button>
        </div>
      </div>

      {filtered.length === 0 ? (
        <EmptyState
          icon={<StackIcon className="size-6" />}
          title="No presets match your filter"
          description="Create a reusable Local or Workspace preset, or clear your search filter to browse official defaults."
          action={
            <Button size="sm" onClick={onCreatePreset}>
              <PlusIcon className="size-4" />
              Create Preset
            </Button>
          }
        />
      ) : (
        <div className="grid gap-3 md:grid-cols-2">
          {filtered.map((preset) => {
            const services = summarizeServices(preset.toml);
            const scopeLabel =
              preset.scope === "system"
                ? "Official"
                : preset.scope === "workspace"
                  ? "Workspace"
                  : "Local";

            return (
              <Card
                key={`${preset.scope}:${preset.id}`}
                className="flex flex-col justify-between border-border/60 bg-card shadow-none transition-colors hover:border-border"
              >
                <CardContent className="flex h-full flex-col justify-between gap-4 p-4">
                  <div className="space-y-2.5">
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <h3 className="truncate text-[13.5px] font-semibold tracking-tight text-foreground">
                            {preset.name}
                          </h3>
                          <Badge
                            variant={preset.scope === "workspace" ? "secondary" : "outline"}
                            className="text-[10px]"
                          >
                            {scopeLabel}
                          </Badge>
                          {preset.is_featured && (
                            <StarIcon
                              size={13}
                              weight="fill"
                              className="shrink-0 text-brand-accent"
                            />
                          )}
                        </div>
                        <p className="mt-0.5 font-mono text-[11px] text-muted-foreground">
                          {preset.slug} · {preset.category}
                        </p>
                      </div>

                      <div className="flex shrink-0 items-center gap-0.5">
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          title="Duplicate & customize"
                          onClick={() => onDuplicatePreset(preset)}
                        >
                          <CopySimpleIcon className="size-3.5" />
                        </Button>
                        {!preset.read_only && (
                          <>
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              title="Edit preset"
                              onClick={() => onEditPreset(preset)}
                            >
                              <PencilSimpleIcon className="size-3.5" />
                            </Button>
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              title="Delete preset"
                              onClick={() => setDeleteTarget(preset)}
                            >
                              <TrashIcon className="size-3.5 text-destructive" />
                            </Button>
                          </>
                        )}
                      </div>
                    </div>

                    {preset.description && (
                      <p className="text-xs leading-relaxed text-muted-foreground">
                        {preset.description}
                      </p>
                    )}

                    {services.length > 0 && (
                      <div className="flex flex-wrap gap-1.5">
                        {services.map((svc) => (
                          <span
                            key={svc.key}
                            className="inline-flex items-center gap-1 rounded-md border border-border/60 bg-background/60 px-2 py-0.5 font-mono text-[10.5px] text-muted-foreground"
                          >
                            <span className="font-semibold text-foreground">{svc.key}</span>
                            <span className="uppercase opacity-60">{svc.kind}</span>
                            {svc.target && <span>{svc.target}</span>}
                          </span>
                        ))}
                      </div>
                    )}
                  </div>

                  <div className="flex items-center justify-between border-t border-border/50 pt-3">
                    <div className="flex flex-wrap gap-1">
                      {preset.tags.slice(0, 3).map((tag) => (
                        <span
                          key={tag}
                          className="font-mono text-[10px] text-muted-foreground/80"
                        >
                          #{tag}
                        </span>
                      ))}
                    </div>
                    <Button size="xs" onClick={() => onUsePreset(preset)}>
                      <RocketLaunchIcon className="size-3.5" />
                      Use as Stack
                    </Button>
                  </div>
                </CardContent>
              </Card>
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
