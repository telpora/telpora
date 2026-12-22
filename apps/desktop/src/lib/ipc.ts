import type {
  AgentSkillStatus,
  AiCopilotConfig,
  AiProvider,
  BreakpointResolution,
  BreakpointRule,
  BreakpointsGlobalStatus,
  CapturedExchange,
  CliInstallStatus,
  DaemonHealth,
  DecoderSummary,
  DetectedStack,
  DiscoveredService,
  EntryDiffResult,
  ExportResponse,
  ManagedTunnel,
  McpClientStatus,
  McpPolicyState,
  MockRule,
  PausedRequest,
  PresetScope,
  ProfileRecord,
  ProfileSnapshot,
  ProjectConfig,
  RegionInfo,
  RuleMatchPreview,
  SaveTargetInput,
  ProxyConfigOverride,
  SavedStack,
  SavedTarget,
  ServiceStatus,
  StackEnvResponse,
  StackPresetRecord,
  TargetHealth,
  TargetKind,
  TargetSecretUpdates,
  TomlDiagnostic,
  TomlSchemaKind,
  TrafficStats,
  WorkspaceSummary,
} from "@telpora/shared";

export interface WorkspacesResponse {
  workspaces: WorkspaceSummary[];
  active_workspace_id?: string | null;
}

export interface DesktopPrefs {
  notifications_enabled: boolean;
  notify_5xx: boolean;
  notify_breakpoints: boolean;
  notify_disconnects: boolean;
  global_shortcut: string;
  onboarding_completed: boolean;
  theme: string;
  crash_reporting: boolean;
  auto_focus_breakpoints?: boolean;
}

export interface PlatformInfo {
  os: string;
  supports_vibrancy: boolean;
  global_shortcut_supported: boolean;
  has_tray_host: boolean;
  is_wayland: boolean;
}

export interface ThemeChangedPayload {
  preference: "system" | "light" | "dark";
  resolved: "light" | "dark";
  supportsVibrancy?: boolean;
}

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  asset_name: string;
  download_url?: string | null;
}

export interface AppNotificationEvent {
  kind: "5xx" | "breakpoint" | "disconnect" | "error";
  title: string;
  body: string;
  target_id: string;
}

export interface StartHttpTunnelInput {
  profile?: string | null;
  name?: string | null;
  target: string;
  subdomain?: string | null;
  domain?: string | null;
  region?: string | null;
  routes?: string[];
  host_header?: string | null;
  request_headers?: string[];
  response_headers?: string[];
  prevent_cors?: boolean;
  no_vite?: boolean;
  apply_saved?: boolean;
  save_target?: boolean;
  source?: string | null;
  saved_target_id?: string | null;
  secret_updates?: TargetSecretUpdates;
  proxy?: ProxyConfigOverride;
  policy?: {
    allow_cidrs?: string[];
    deny_cidrs?: string[];
    allow_presets?: string[];
    basic_auth?: string | null;
    bearer_token?: string | null;
    email_auth?: string[];
    verify_webhook?: string | null;
    rate_limit_rpm?: number | null;
    max_payload_bytes?: number | null;
  };
}

export interface StartTcpTunnelInput {
  profile?: string | null;
  name?: string | null;
  target: string;
  remote_port?: number | null;
  region?: string | null;
  allow_cidrs?: string[];
  deny_cidrs?: string[];
  apply_saved?: boolean;
  save_target?: boolean;
  saved_target_id?: string | null;
}

export interface StartStaticFolderInput {
  profile?: string | null;
  name?: string | null;
  folder_path: string;
  subdomain?: string | null;
  domain?: string | null;
  region?: string | null;
  spa?: boolean;
  dir_listing?: boolean;
  prevent_cors?: boolean;
  apply_saved?: boolean;
  save_target?: boolean;
  saved_target_id?: string | null;
  secret_updates?: TargetSecretUpdates;
  policy?: StartHttpTunnelInput["policy"];
}

export interface InspectorEventPayload {
  kind:
    | "entry_recorded"
    | "entry_updated"
    | "ws_frame"
    | "sse_event"
    | "breakpoint_hit"
    | "breakpoint_resolved"
    | "cleared"
    | "capture_paused_changed";
  entry?: CapturedExchange;
  entry_id?: string;
  frame?: CapturedExchange["ws_frames"][number];
  event?: CapturedExchange["sse_events"][number];
  paused?: PausedRequest;
  pause_id?: string;
  tunnel?: string | null;
  paused_scopes?: string[];
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function extractJsonMessage(raw: string): string | null {
  try {
    const parsed = JSON.parse(raw) as Record<string, unknown> | null;
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return null;

    if (parsed.errors && typeof parsed.errors === "object" && !Array.isArray(parsed.errors)) {
      for (const value of Object.values(parsed.errors as Record<string, unknown>)) {
        if (Array.isArray(value) && typeof value[0] === "string" && value[0].trim()) {
          return value[0].trim();
        }
        if (typeof value === "string" && value.trim()) {
          return value.trim();
        }
      }
    }

    for (const key of ["message", "error_description", "detail", "error"]) {
      const candidate = parsed[key];
      if (typeof candidate === "string" && candidate.trim()) {
        return candidate.trim();
      }
    }
  } catch {
    return null;
  }
  return null;
}

export function formatIpcError(err: unknown): string {
  const raw =
    err instanceof Error
      ? err.message
      : typeof err === "string"
        ? err
        : err && typeof err === "object" && "message" in err && typeof err.message === "string"
          ? err.message
          : String(err);

  const trimmed = raw.trim();
  if (!trimmed) return "Something went wrong. Please try again.";

  // Direct JSON payload
  if (trimmed.startsWith("{") && trimmed.endsWith("}")) {
    const extracted = extractJsonMessage(trimmed);
    if (extracted) return extracted;
  }

  // Prefixed errors like `HTTP 403: {"message":"..."}` or `daemon IPC error (HTTP 400): {...}`
  const jsonStart = trimmed.indexOf("{");
  const jsonEnd = trimmed.lastIndexOf("}");
  if (jsonStart !== -1 && jsonEnd > jsonStart) {
    const extracted = extractJsonMessage(trimmed.slice(jsonStart, jsonEnd + 1));
    if (extracted) return extracted;
  }

  // Strip noisy `HTTP 4xx: ` prefix when followed by a clean human-readable message
  const httpPrefix = trimmed.match(/^(?:daemon IPC error \()?HTTP\s+\d{3}\)?:\s*(.+)$/i);
  if (httpPrefix && httpPrefix[1]?.trim()) {
    return httpPrefix[1].trim();
  }

  return trimmed;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntime()) {
    throw new Error(`Tauri runtime unavailable for command '${cmd}'`);
  }
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke<T>(cmd, args);
  } catch (err) {
    throw new Error(formatIpcError(err));
  }
}

export async function listenEvent<T>(
  eventName: string,
  handler: (payload: T) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  const unlisten = await listen<T>(eventName, (evt) => handler(evt.payload));
  return () => {
    unlisten();
  };
}

export async function emitEvent<T>(eventName: string, payload: T): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    const { emit } = await import("@tauri-apps/api/event");
    await emit(eventName, payload);
  } catch {
    // Gracefully ignore when event emission is unavailable.
  }
}

export async function openExternalUrl(url: string): Promise<void> {
  if (isTauriRuntime()) {
    const { openUrl } = await import("@tauri-apps/plugin-opener");
    await openUrl(url);
  } else {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}

export async function writeClipboardText(text: string): Promise<void> {
  if (isTauriRuntime()) {
    try {
      const { writeText } = await import("@tauri-apps/plugin-clipboard-manager");
      await writeText(text);
      return;
    } catch {
      // Fall back to browser clipboard API if plugin call fails.
    }
  }
  await navigator.clipboard.writeText(text);
}

export async function pickFolderDialog(title = "Select folder to share"): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const selected = await open({
    directory: true,
    multiple: false,
    title,
  });
  return typeof selected === "string" ? selected : null;
}

export async function pickTomlFileDialog(title = "Select telpora.toml file"): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const selected = await open({
    directory: false,
    multiple: false,
    title,
    filters: [{ name: "TOML", extensions: ["toml"] }],
  });
  return typeof selected === "string" ? selected : null;
}

export const ipc = {
  // Tunnels
  listTunnels: () => call<ManagedTunnel[]>("list_tunnels"),
  startHttpTunnel: (request: StartHttpTunnelInput) =>
    call<ManagedTunnel>("start_http_tunnel", { request }),
  startTcpTunnel: (request: StartTcpTunnelInput) =>
    call<ManagedTunnel>("start_tcp_tunnel", { request }),
  startStaticFolderTunnel: (request: StartStaticFolderInput) =>
    call<ManagedTunnel>("start_static_folder_tunnel", { request }),
  stopTunnel: (id: string) => call<boolean>("stop_tunnel", { id }),
  stopAllTunnels: () => call<void>("stop_all_tunnels"),
  discoverLocalServices: () => call<DiscoveredService[]>("discover_local_services"),
  renderTunnelQr: (url: string) => call<string>("render_tunnel_qr", { url }),
  listDismissedProxyWarnings: () => call<string[]>("list_dismissed_proxy_warnings"),
  dismissProxyWarning: (key: string) => call<void>("dismiss_proxy_warning", { key }),
  resetDismissedProxyWarnings: (key?: string | null) =>
    call<void>("reset_dismissed_proxy_warnings", { key: key ?? null }),
  listSavedTargets: (kind?: TargetKind | null) =>
    call<SavedTarget[]>("list_saved_targets", { kind: kind ?? null }),
  saveTarget: (request: SaveTargetInput) => call<SavedTarget>("save_target", { request }),
  deleteSavedTarget: (id: string) => call<boolean>("delete_saved_target", { id }),
  startSavedTarget: (id: string) => call<ManagedTunnel>("start_saved_target", { id }),

  // Inspector, Breakpoints, Mocks
  listInspectorEntries: (filter?: Record<string, unknown>) =>
    call<CapturedExchange[]>("list_inspector_entries", { filter: filter ?? null }),
  getInspectorEntry: (id: string) => call<CapturedExchange>("get_inspector_entry", { id }),
  clearInspectorEntries: (tunnel?: string | null) =>
    call<void>("clear_inspector_entries", { tunnel: tunnel ?? null }),
  replayInspectorEntry: (id: string, target?: string | null) =>
    call<CapturedExchange>("replay_inspector_entry", { id, target: target ?? null }),
  replayInspectorModified: (payload: {
    parent_entry_id?: string | null;
    target_base_url: string;
    method: string;
    path: string;
    headers: Array<[string, string]>;
    body: number[];
  }) => call<CapturedExchange>("replay_inspector_modified", { payload }),
  exportInspectorEntry: (id: string, format: string) =>
    call<ExportResponse>("export_inspector_entry", { id, format }),
  diffInspectorEntries: (leftId: string, rightId: string) =>
    call<EntryDiffResult>("diff_inspector_entries", { leftId, rightId }),
  getInspectorStats: () => call<TrafficStats>("get_inspector_stats"),
  getPausedCaptures: () => call<string[]>("get_paused_captures"),
  setCapturePaused: (scopeKey: string, paused: boolean) =>
    call<string[]>("set_capture_paused", { scopeKey, paused }),
  listBreakpointRules: () => call<BreakpointRule[]>("list_breakpoint_rules"),
  upsertBreakpointRule: (rule: BreakpointRule) =>
    call<BreakpointRule>("upsert_breakpoint_rule", { rule }),
  deleteBreakpointRule: (id: string) => call<boolean>("delete_breakpoint_rule", { id }),
  listPausedRequests: () => call<PausedRequest[]>("list_paused_requests"),
  resolvePausedRequest: (pauseId: string, resolution: BreakpointResolution) =>
    call<boolean>("resolve_paused_request", { pauseId, resolution }),
  getBreakpointsGlobalStatus: () =>
    call<BreakpointsGlobalStatus>("get_breakpoints_global_status"),
  setBreakpointsGlobalStatus: (enabled: boolean) =>
    call<BreakpointsGlobalStatus>("set_breakpoints_global_status", { enabled }),
  previewBreakpointRule: (rule: BreakpointRule) =>
    call<RuleMatchPreview>("preview_breakpoint_rule", { rule }),
  resetBreakpointHits: (id: string) =>
    call<BreakpointRule>("reset_breakpoint_hits", { id }),
  resolveAllPausedRequests: (abort: boolean) =>
    call<number>("resolve_all_paused_requests", { abort }),
  listMockRules: () => call<MockRule[]>("list_mock_rules"),
  upsertMockRule: (rule: MockRule) => call<MockRule>("upsert_mock_rule", { rule }),
  deleteMockRule: (id: string) => call<boolean>("delete_mock_rule", { id }),

  // Stacks & Presets (D20)
  parseStackToml: (rawToml: string) => call<ProjectConfig>("parse_stack_toml", { rawToml }),
  validateToml: (kind: TomlSchemaKind, rawToml: string) =>
    call<TomlDiagnostic[]>("validate_toml", { kind, rawToml }),
  formatStackToml: (config: ProjectConfig) => call<string>("format_stack_toml", { config }),
  loadStackFile: (path: string) => call<string>("load_stack_file", { path }),
  saveStackFile: (path: string, rawToml: string) =>
    call<void>("save_stack_file", { path, rawToml }),
  startStack: (request: {
    name: string;
    stack_id?: string | null;
    profile?: string | null;
    config: ProjectConfig;
    base_dir?: string | null;
    file_path?: string | null;
    no_inbox_replay?: boolean;
  }) => call<ManagedTunnel>("start_stack", { request }),
  listSavedStacks: () => call<SavedStack[]>("list_saved_stacks"),
  saveStack: (request: {
    id?: string | null;
    name: string;
    description?: string;
    toml: string;
    file_path?: string | null;
    profile?: string | null;
    preset_slug?: string | null;
    write_to_disk?: boolean;
  }) => call<SavedStack>("save_stack", { request }),
  linkStackFile: (filePath: string, profile?: string | null) =>
    call<SavedStack>("link_stack_file", { filePath, profile: profile ?? null }),
  detectFolderStack: (folderPath: string) =>
    call<DetectedStack>("detect_folder_stack", { folderPath }),
  deleteSavedStack: (id: string) => call<boolean>("delete_saved_stack", { id }),
  startSavedStack: (id: string) => call<ManagedTunnel>("start_saved_stack", { id }),
  stopSavedStack: (id: string) => call<boolean>("stop_saved_stack", { id }),
  probeStackHealth: (id: string) => call<TargetHealth[]>("probe_stack_health", { id }),
  getStackEnv: (id: string) => call<StackEnvResponse>("get_stack_env", { id }),
  listPresets: (profile?: string | null, refresh = false) =>
    call<StackPresetRecord[]>("list_presets", { profile: profile ?? null, refresh }),
  savePreset: (request: {
    id?: string | null;
    scope: PresetScope;
    slug: string;
    name: string;
    description?: string;
    category: string;
    tags: string[];
    toml: string;
    profile?: string | null;
  }) => call<StackPresetRecord>("save_preset", { request }),
  deletePreset: (id: string, scope: PresetScope, profile?: string | null) =>
    call<boolean>("delete_preset", { id, scope, profile: profile ?? null }),

  // Profiles & Auth (D22 OAuth 2.1 + Workspaces)
  getDefaultCloudUrl: () => call<string>("get_default_cloud_url"),
  loginWithBrowser: (serverUrl?: string | null, profileName?: string | null) =>
    call<ProfileSnapshot>("login_with_browser", {
      serverUrl: serverUrl ?? null,
      profileName: profileName ?? null,
    }),
  cancelBrowserLogin: () => call<boolean>("cancel_browser_login"),
  connectWithToken: (serverUrl: string | null, token: string, profileName?: string | null) =>
    call<ProfileSnapshot>("connect_with_token", {
      serverUrl,
      token,
      profileName: profileName ?? null,
    }),
  listWorkspaces: () => call<WorkspacesResponse>("list_workspaces"),
  switchWorkspace: (workspaceId: string, profileName?: string | null) =>
    call<ProfileSnapshot>("switch_workspace", {
      profileName: profileName ?? null,
      workspaceId,
    }),
  provisionMcpToken: (profileName?: string | null) =>
    call<boolean>("provision_mcp_token", { profileName: profileName ?? null }),
  listProfiles: () => call<ProfileRecord[]>("list_profiles"),
  getActiveProfile: () => call<ProfileSnapshot>("get_active_profile"),
  selectProfile: (name: string) => call<ProfileSnapshot>("select_profile", { name }),
  logoutProfile: (name: string) => call<boolean>("logout_profile", { name }),
  deleteProfile: (name: string) => call<boolean>("delete_profile", { name }),
  deleteProfileToken: (profileName: string, slot: "interactive" | "mcp") =>
    call<boolean>("delete_profile_token", { profileName, slot }),

  // Cloud & Resources
  listRegions: (profileName?: string | null) =>
    call<RegionInfo[]>("list_regions", { profileName: profileName ?? null }),
  listSubdomains: (profileName?: string | null) =>
    call<unknown>("list_subdomains", { profileName: profileName ?? null }),
  reserveSubdomain: (name: string, profileName?: string | null) =>
    call<unknown>("reserve_subdomain", { name, profileName: profileName ?? null }),
  deleteSubdomain: (id: string, profileName?: string | null) =>
    call<unknown>("delete_subdomain", { id, profileName: profileName ?? null }),
  listDomains: (profileName?: string | null) =>
    call<unknown>("list_domains", { profileName: profileName ?? null }),
  addDomain: (host: string, profileName?: string | null) =>
    call<unknown>("add_domain", { host, profileName: profileName ?? null }),
  verifyDomain: (id: string, profileName?: string | null) =>
    call<unknown>("verify_domain", { id, profileName: profileName ?? null }),
  deleteDomain: (id: string, profileName?: string | null) =>
    call<unknown>("delete_domain", { id, profileName: profileName ?? null }),
  listTcpPorts: (profileName?: string | null) =>
    call<unknown>("list_tcp_ports", { profileName: profileName ?? null }),
  reserveTcpPort: (port?: number | null, profileName?: string | null) =>
    call<unknown>("reserve_tcp_port", { port: port ?? null, profileName: profileName ?? null }),
  deleteTcpPort: (id: string, profileName?: string | null) =>
    call<unknown>("delete_tcp_port", { id, profileName: profileName ?? null }),
  listInbox: (limit?: number, profileName?: string | null) =>
    call<unknown>("list_inbox", { limit: limit ?? 50, profileName: profileName ?? null }),
  replayInbox: (deliveryId: string, profileName?: string | null) =>
    call<unknown>("replay_inbox", { deliveryId, profileName: profileName ?? null }),

  // BYOK AI Copilot
  getAiCopilotConfig: () => call<AiCopilotConfig>("get_ai_copilot_config"),
  saveAiCopilotConfig: (update: {
    enabled: boolean;
    provider: AiProvider;
    model: string;
    base_url?: string | null;
    api_key?: string | null;
  }) => call<AiCopilotConfig>("save_ai_copilot_config", { update }),
  testAiCopilotConnection: () => call<string>("test_ai_copilot_connection"),
  aiExplainEntry: (entryId: string) => call<string>("ai_explain_entry", { entryId }),
  aiGenerateMock: (prompt: string, scopeKey?: string | null) =>
    call<MockRule>("ai_generate_mock", { prompt, scopeKey: scopeKey ?? null }),
  aiGenerateDecoder: (entryId: string) => call<string>("ai_generate_decoder", { entryId }),
  aiGenerateStack: (prompt: string) => call<string>("ai_generate_stack", { prompt }),

  // MCP & AI Clients
  getMcpPolicy: () => call<McpPolicyState>("get_mcp_policy"),
  confirmMcpPort: (request: { port: number; reason: string; confirmation_phrase: string }) =>
    call<McpPolicyState>("confirm_mcp_port", { request }),
  revokeMcpPort: (port: number) => call<McpPolicyState>("revoke_mcp_port", { port }),
  detectAiClients: () => call<McpClientStatus[]>("detect_ai_clients"),
  installAiClientMcp: (clientId: string, readOnly: boolean) =>
    call<McpClientStatus>("install_ai_client_mcp", { clientId, readOnly }),
  uninstallAiClientMcp: (clientId: string) =>
    call<McpClientStatus>("uninstall_ai_client_mcp", { clientId }),
  getAgentSkillStatus: (global: boolean) =>
    call<AgentSkillStatus>("get_agent_skill_status", { global }),
  installAgentSkill: (global: boolean) =>
    call<AgentSkillStatus>("install_agent_skill", { global }),

  // System, Daemon, CLI Installer, Decoders
  getDaemonHealth: () => call<DaemonHealth | null>("get_daemon_health"),
  ensureDaemonRunning: () => call<DaemonHealth>("ensure_daemon_running"),
  stopDaemon: () => call<boolean>("stop_daemon"),
  restartDaemon: () => call<DaemonHealth>("restart_daemon"),
  getDaemonServiceStatus: () => call<ServiceStatus>("get_daemon_service_status"),
  installDaemonService: () => call<ServiceStatus>("install_daemon_service"),
  uninstallDaemonService: () => call<ServiceStatus>("uninstall_daemon_service"),
  openLogsFolder: () => call<string>("open_logs_folder"),
  buildDiagnosticsBundle: () => call<string>("build_diagnostics_bundle"),
  getCliInstallStatus: () => call<CliInstallStatus>("get_cli_install_status"),
  installCliToPath: () => call<CliInstallStatus>("install_cli_to_path"),
  uninstallCliFromPath: () => call<CliInstallStatus>("uninstall_cli_from_path"),
  listDecoders: () => call<DecoderSummary[]>("list_decoders"),
  saveCustomDecoder: (request: { name: string; raw_toml: string }) =>
    call<DecoderSummary[]>("save_custom_decoder", { request }),
  deleteCustomDecoder: (name: string) => call<boolean>("delete_custom_decoder", { name }),
  testCustomDecoder: (request: {
    raw_toml: string;
    path: string;
    headers: Array<[string, string]>;
    body: string;
  }) => call<unknown>("test_custom_decoder", { request }),
  reloadDecoders: () => call<boolean>("reload_decoders"),
  getDesktopPrefs: () => call<DesktopPrefs>("get_desktop_prefs"),
  saveDesktopPrefs: (prefs: DesktopPrefs) => call<DesktopPrefs>("save_desktop_prefs", { prefs }),
  getPlatformInfo: () => call<PlatformInfo>("get_platform_info"),
  setWindowTheme: (theme: "system" | "light" | "dark") =>
    call<"light" | "dark">("set_window_theme", { theme }),
  getAutostartEnabled: () => call<boolean>("get_autostart_enabled"),
  setAutostartEnabled: (enabled: boolean) =>
    call<boolean>("set_autostart_enabled", { enabled }),
  checkCliUpdate: () => call<UpdateCheckResult>("check_cli_update"),
  openMainWindow: () => call<void>("open_main_window"),
  hideTrayWindow: () => call<void>("hide_tray_window"),
  quitUiKeepTunnels: () => call<void>("quit_ui_keep_tunnels"),
  stopAllAndQuit: () => call<void>("stop_all_and_quit"),
};
