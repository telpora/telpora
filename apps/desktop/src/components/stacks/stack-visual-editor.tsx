import {
  FolderOpenIcon,
  GlobeIcon,
  HardDrivesIcon,
  PlusIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { ProjectConfig, ProjectTunnelConfig, TargetHealth } from "@telpora/shared";
import {
  Button,
  Input,
  InputGroup,
  InputGroupActions,
  PortInput,
  ProtocolBadge,
  SectionCard,
  SelectInput,
  SettingRow,
  StatusBadge,
  Switch,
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
    <div className="space-y-4">
      {entries.map(([key, svc]) => {
        const mode: "http" | "static" | "tcp" =
          svc.kind === "tcp" ? "tcp" : isStaticLike(svc) ? "static" : "http";
        const probe = health.find((h) => h.key === key);

        return (
          <SectionCard
            key={key}
            icon={
              mode === "tcp" ? (
                <HardDrivesIcon weight="duotone" />
              ) : mode === "static" ? (
                <FolderOpenIcon weight="duotone" />
              ) : (
                <GlobeIcon weight="duotone" />
              )
            }
            title={<span className="font-mono text-[13.5px]">{key}</span>}
            badge={
              <div className="flex items-center gap-1.5">
                <ProtocolBadge protocol={mode} />
                {probe ? (
                  <span title={probe.detail}>
                    <StatusBadge
                      status={probe.reachable ? "active" : "warning"}
                      label={probe.reachable ? "Listening" : "Offline"}
                    />
                  </span>
                ) : null}
              </div>
            }
            actions={
              entries.length > 1 ? (
                <Button
                  size="icon-xs"
                  variant="ghost"
                  title={`Remove ${key}`}
                  className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                  onClick={() => removeService(key)}
                >
                  <TrashIcon size={14} />
                </Button>
              ) : undefined
            }
          >
            <div className="space-y-4">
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

                {mode === "static" ? (
                  <div className="space-y-1.5">
                    <label className="text-[13px] font-medium text-text-title">Folder Path</label>
                    <InputGroup>
                      <Input
                        type="text"
                        value={svc.target}
                        onChange={(e) => updateService(key, { target: e.target.value })}
                        placeholder="./dist"
                        className="font-mono text-[13px]"
                      />
                      <InputGroupActions>
                        <Button
                          type="button"
                          variant="secondary"
                          size="icon-xs"
                          title="Browse folder"
                          onClick={() =>
                            void pickFolderDialog("Choose static folder").then((dir) => {
                              if (dir) updateService(key, { target: dir });
                            })
                          }
                        >
                          <FolderOpenIcon className="size-3.5" />
                        </Button>
                      </InputGroupActions>
                    </InputGroup>
                  </div>
                ) : (
                  <TextInput
                    label="Local Target"
                    value={svc.target}
                    onChange={(v) => updateService(key, { target: v })}
                    placeholder={mode === "tcp" ? "127.0.0.1:5432" : "3000"}
                  />
                )}
              </div>

              <div className="grid gap-3 sm:grid-cols-2">
                {mode === "tcp" ? (
                  <PortInput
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

              {mode !== "tcp" ? (
                <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
                  <SettingRow
                    title="Permissive CORS preflight"
                    description="Inject Access-Control-Allow-Origin headers for local frontend testing."
                    control={
                      <Switch
                        size="sm"
                        checked={svc.prevent_cors}
                        onCheckedChange={(v) => updateService(key, { prevent_cors: v })}
                      />
                    }
                  />
                  {mode === "static" ? (
                    <SettingRow
                      title="SPA index.html fallback"
                      description="Route unknown paths back to index.html for client-side routers."
                      control={
                        <Switch
                          size="sm"
                          checked={svc.spa}
                          onCheckedChange={(v) => updateService(key, { spa: v })}
                        />
                      }
                    />
                  ) : null}
                </div>
              ) : null}
            </div>
          </SectionCard>
        );
      })}

      <div className="flex flex-wrap items-center gap-2 pt-1">
        <Button size="xs" variant="outline" onClick={() => addService("http")}>
          <PlusIcon size={13} />
          Add HTTP Service
        </Button>
        <Button size="xs" variant="outline" onClick={() => addService("static")}>
          <FolderOpenIcon size={13} />
          Add Static Folder
        </Button>
        <Button size="xs" variant="outline" onClick={() => addService("tcp")}>
          <HardDrivesIcon size={13} />
          Add TCP Service
        </Button>
      </div>
    </div>
  );
}
