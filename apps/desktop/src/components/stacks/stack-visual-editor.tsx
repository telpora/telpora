import {
  FolderOpenIcon,
  GlobeIcon,
  HardDrivesIcon,
  PlusIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { ProjectConfig, ProjectTunnelConfig, TargetHealth } from "@telpora/shared";
import {
  Badge,
  Button,
  Card,
  CardContent,
  NumberInput,
  SelectInput,
  SwitchInput,
  TextInput,
} from "@telpora/ui";
import { pickFolderDialog } from "../../lib/ipc";

interface StackVisualEditorProps {
  config: ProjectConfig;
  health: TargetHealth[];
  onChange: (next: ProjectConfig) => void;
}

function emptyTunnel(kind: "http" | "tcp", target: string): ProjectTunnelConfig {
  return {
    kind,
    target,
    subdomain: null,
    domain: null,
    port: null,
    host_header: null,
    spa: false,
    dir_listing: false,
    prevent_cors: kind === "http",
    env_key: null,
    replay_inbox: kind === "http",
    routes: [],
    headers: { request_set: {}, response_set: {} },
    policy: {
      allow_cidrs: [],
      deny_cidrs: [],
      allow_presets: [],
      basic_auth: null,
      bearer_token: null,
      email_auth: [],
      verify_webhook: null,
      rate_limit_rpm: null,
      max_payload_bytes: null,
    },
  };
}

function isStaticLike(entry: ProjectTunnelConfig): boolean {
  if (entry.kind === "tcp") return false;
  const t = entry.target.trim();
  return t.startsWith(".") || t.startsWith("/") || t.includes("\\");
}

export function StackVisualEditor({ config, health, onChange }: StackVisualEditorProps) {
  const entries = Object.entries(config.tunnels);

  const updateService = (key: string, patch: Partial<ProjectTunnelConfig>) => {
    const existing = config.tunnels[key];
    if (!existing) return;
    onChange({
      ...config,
      tunnels: {
        ...config.tunnels,
        [key]: { ...existing, ...patch },
      },
    });
  };

  const renameService = (oldKey: string, rawNext: string) => {
    const nextKey = rawNext.trim().toLowerCase().replace(/[^a-z0-9_-]/g, "");
    if (!nextKey || nextKey === oldKey || config.tunnels[nextKey]) return;
    const rebuilt: Record<string, ProjectTunnelConfig> = {};
    for (const [k, v] of Object.entries(config.tunnels)) {
      rebuilt[k === oldKey ? nextKey : k] = v;
    }
    onChange({ ...config, tunnels: rebuilt });
  };

  const removeService = (key: string) => {
    const rebuilt = { ...config.tunnels };
    delete rebuilt[key];
    onChange({ ...config, tunnels: rebuilt });
  };

  const addService = (mode: "http" | "static" | "tcp") => {
    let idx = entries.length + 1;
    const prefix = mode === "tcp" ? "db" : mode === "static" ? "site" : "svc";
    let key = `${prefix}${idx}`;
    while (config.tunnels[key]) {
      idx += 1;
      key = `${prefix}${idx}`;
    }
    const entry =
      mode === "tcp"
        ? emptyTunnel("tcp", "127.0.0.1:5432")
        : mode === "static"
          ? { ...emptyTunnel("http", "./dist"), spa: true }
          : emptyTunnel("http", "3000");

    onChange({
      ...config,
      tunnels: {
        ...config.tunnels,
        [key]: entry,
      },
    });
  };

  return (
    <div className="space-y-3">
      {entries.map(([key, svc]) => {
        const mode: "http" | "static" | "tcp" =
          svc.kind === "tcp" ? "tcp" : isStaticLike(svc) ? "static" : "http";
        const probe = health.find((h) => h.key === key);

        return (
          <Card key={key} className="border-border/60 bg-card/80 shadow-none">
            <CardContent className="space-y-3 p-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <div className="flex size-8 items-center justify-center rounded-lg bg-foreground/[0.06] text-foreground">
                    {mode === "tcp" ? (
                      <HardDrivesIcon size={16} weight="duotone" />
                    ) : mode === "static" ? (
                      <FolderOpenIcon size={16} weight="duotone" />
                    ) : (
                      <GlobeIcon size={16} weight="duotone" />
                    )}
                  </div>
                  <div className="flex items-center gap-2">
                    <span className="font-mono text-xs font-semibold text-foreground">
                      tunnels.{key}
                    </span>
                    <Badge variant="outline" className="text-[10px] uppercase">
                      {mode}
                    </Badge>
                    {probe && (
                      <span
                        title={probe.detail}
                        className={
                          probe.reachable
                            ? "inline-flex items-center gap-1.5 rounded-full bg-emerald-500/12 px-2 py-0.5 text-[10px] font-medium text-emerald-500"
                            : "inline-flex items-center gap-1.5 rounded-full bg-amber-500/12 px-2 py-0.5 text-[10px] font-medium text-amber-500"
                        }
                      >
                        <span
                          className={
                            probe.reachable
                              ? "size-1.5 rounded-full bg-emerald-500"
                              : "size-1.5 rounded-full bg-amber-500"
                          }
                        />
                        {probe.reachable ? "Listening" : "Offline"}
                      </span>
                    )}
                  </div>
                </div>

                {entries.length > 1 && (
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    title={`Remove ${key}`}
                    onClick={() => removeService(key)}
                  >
                    <TrashIcon className="size-3.5 text-destructive" />
                  </Button>
                )}
              </div>

              <div className="grid gap-3 sm:grid-cols-3">
                <TextInput
                  label="Service Key"
                  value={key}
                  onChange={(v) => renameService(key, v)}
                  placeholder="web"
                />
                <SelectInput
                  label="Protocol"
                  value={mode}
                  onChange={(nextMode) => {
                    if (nextMode === "tcp") {
                      updateService(key, {
                        kind: "tcp",
                        target: svc.target.includes(":") ? svc.target : "127.0.0.1:5432",
                        subdomain: null,
                        domain: null,
                        prevent_cors: false,
                        spa: false,
                      });
                    } else if (nextMode === "static") {
                      updateService(key, {
                        kind: "http",
                        target: isStaticLike(svc) ? svc.target : "./dist",
                        port: null,
                        spa: true,
                      });
                    } else {
                      updateService(key, {
                        kind: "http",
                        target: isStaticLike(svc) || svc.kind === "tcp" ? "3000" : svc.target,
                        port: null,
                        spa: false,
                      });
                    }
                  }}
                  options={[
                    { value: "http", label: "HTTP / WS / SSE" },
                    { value: "static", label: "Static Folder" },
                    { value: "tcp", label: "Raw TCP" },
                  ]}
                />

                <div className="flex items-end gap-1.5">
                  <div className="min-w-0 flex-1">
                    <TextInput
                      label={mode === "static" ? "Folder Path" : "Local Target"}
                      value={svc.target}
                      onChange={(v) => updateService(key, { target: v })}
                      placeholder={
                        mode === "tcp"
                          ? "127.0.0.1:5432"
                          : mode === "static"
                            ? "./dist"
                            : "3000"
                      }
                    />
                  </div>
                  {mode === "static" && (
                    <Button
                      type="button"
                      variant="outline"
                      size="icon"
                      title="Browse folder"
                      onClick={() =>
                        void pickFolderDialog("Choose static folder").then((dir) => {
                          if (dir) updateService(key, { target: dir });
                        })
                      }
                    >
                      <FolderOpenIcon className="size-4" />
                    </Button>
                  )}
                </div>
              </div>

              <div className="grid gap-3 sm:grid-cols-2">
                {mode === "tcp" ? (
                  <NumberInput
                    label="Requested Remote Port"
                    optional
                    value={svc.port ?? ""}
                    onChange={(v) =>
                      updateService(key, { port: typeof v === "number" ? v : null })
                    }
                    placeholder="Auto-assign"
                  />
                ) : (
                  <TextInput
                    label="Reserved Subdomain"
                    optional
                    value={svc.subdomain ?? ""}
                    onChange={(v) =>
                      updateService(key, { subdomain: v.trim() ? v.trim() : null })
                    }
                    placeholder="Auto-assigned"
                  />
                )}
                <TextInput
                  label=".env Export Key"
                  optional
                  value={svc.env_key ?? ""}
                  onChange={(v) =>
                    updateService(key, { env_key: v.trim() ? v.trim() : null })
                  }
                  placeholder={`${key.toUpperCase()}_URL`}
                />
              </div>

              {mode !== "tcp" && (
                <div className="flex flex-wrap items-center gap-5 pt-0.5">
                  <SwitchInput
                    label="Enable CORS preflight"
                    checked={svc.prevent_cors}
                    onChange={(v) => updateService(key, { prevent_cors: v })}
                  />
                  {mode === "static" && (
                    <SwitchInput
                      label="SPA index.html fallback"
                      checked={svc.spa}
                      onChange={(v) => updateService(key, { spa: v })}
                    />
                  )}
                </div>
              )}
            </CardContent>
          </Card>
        );
      })}

      <div className="flex flex-wrap items-center gap-2 pt-1">
        <Button size="xs" variant="outline" onClick={() => addService("http")}>
          <PlusIcon className="size-3.5" />
          Add HTTP Service
        </Button>
        <Button size="xs" variant="outline" onClick={() => addService("static")}>
          <FolderOpenIcon className="size-3.5" />
          Add Static Folder
        </Button>
        <Button size="xs" variant="outline" onClick={() => addService("tcp")}>
          <HardDrivesIcon className="size-3.5" />
          Add TCP Service
        </Button>
      </div>
    </div>
  );
}
