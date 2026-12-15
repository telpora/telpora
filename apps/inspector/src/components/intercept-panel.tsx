import { useEffect, useState } from "preact/hooks";
import {
  deleteBreakpointRule,
  deleteMockRule,
  resetBreakpointHits,
  resolveAllPausedRequests,
  resolvePausedRequest,
  setBreakpointsGlobalStatus,
  upsertBreakpointRule,
  upsertMockRule,
} from "../api";
import { PlusIcon, ShieldIcon, TrashIcon } from "../icons";
import {
  decodeBytes,
  encodeBytes,
  type BreakpointPhase,
  type BreakpointRule,
  type MockRule,
  type PausedRequest,
} from "../types";

interface InterceptPanelProps {
  breakpoints: BreakpointRule[];
  paused: PausedRequest[];
  mocks: MockRule[];
  globalEnabled: boolean;
  onGlobalEnabledChange: (enabled: boolean) => void;
  onRefresh: () => void;
}

function phaseLabel(phase?: BreakpointPhase): string {
  switch (phase) {
    case "response":
      return "RES";
    case "both":
      return "REQ+RES";
    case "websocket":
      return "WS";
    default:
      return "REQ";
  }
}

function phaseBadgeClass(phase?: BreakpointPhase): string {
  switch (phase) {
    case "response":
      return "bg-info-soft text-info";
    case "both":
      return "bg-warning-soft text-warning";
    case "websocket":
      return "bg-brand-accent-soft text-foreground dark:text-brand-accent";
    default:
      return "bg-surface-recessed text-text-secondary";
  }
}

function useCountdownSeconds(expiresAtUnixMs: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  return Math.max(0, Math.ceil((expiresAtUnixMs - now) / 1000));
}

function ToggleSwitch({
  checked,
  label,
  onChange,
}: {
  checked: boolean;
  label: string;
  onChange: () => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={onChange}
      class={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full p-0.5 transition-colors ${
        checked ? "bg-primary" : "bg-surface-recessed"
      }`}
    >
      <span
        class={`size-4 rounded-full bg-card shadow-xs transition-transform ${
          checked ? "translate-x-4" : "translate-x-0"
        }`}
      />
    </button>
  );
}

function PausedCard({
  item,
  onResolved,
}: {
  item: PausedRequest;
  onResolved: () => void;
}) {
  const phase = item.phase ?? "request";
  const remainingSecs = useCountdownSeconds(item.expires_at_unix_ms || item.paused_at_unix_ms + 300_000);

  const [method, setMethod] = useState(item.method);
  const [path, setPath] = useState(item.path);
  const [body, setBody] = useState(() => decodeBytes(item.body));
  const [bodyTouched, setBodyTouched] = useState(false);

  const [respondStatus, setRespondStatus] = useState(200);
  const [respondBody, setRespondBody] = useState('{"mocked":true}');

  const [resStatus, setResStatus] = useState(item.response_status ?? 200);
  const [resBody, setResBody] = useState(() => decodeBytes(item.response_body ?? []));
  const [resBodyTouched, setResBodyTouched] = useState(false);

  const [wsPayload, setWsPayload] = useState(() => decodeBytes(item.body ?? []));
  const [wsTouched, setWsTouched] = useState(false);
  const [busy, setBusy] = useState(false);

  const act = async (
    mode:
      | "continue"
      | "continue_and_break"
      | "continue_response"
      | "continue_ws"
      | "drop_ws"
      | "respond"
      | "abort",
  ) => {
    setBusy(true);
    try {
      if (mode === "continue" || mode === "continue_and_break") {
        const sendBody =
          bodyTouched || (!item.body_truncated && !item.body_is_binary)
            ? encodeBytes(body)
            : null;
        await resolvePausedRequest(item.id, {
          action: "continue",
          method,
          path,
          headers: item.headers,
          body: sendBody,
          break_on_response: mode === "continue_and_break",
        });
      } else if (mode === "continue_response") {
        const sendBody =
          resBodyTouched ||
          (!item.response_body_truncated && !item.response_body_is_binary)
            ? encodeBytes(resBody)
            : null;
        await resolvePausedRequest(item.id, {
          action: "continue_response",
          status: resStatus,
          headers: item.response_headers ?? [],
          body: sendBody,
        });
      } else if (mode === "continue_ws") {
        await resolvePausedRequest(item.id, {
          action: "continue_ws_frame",
          payload: wsTouched ? encodeBytes(wsPayload) : null,
          is_binary: item.ws_opcode === "binary",
        });
      } else if (mode === "drop_ws") {
        await resolvePausedRequest(item.id, {
          action: "drop_ws_frame",
        });
      } else if (mode === "respond") {
        await resolvePausedRequest(item.id, {
          action: "respond",
          status: respondStatus,
          headers: [["content-type", "application/json"]],
          body: encodeBytes(respondBody),
        });
      } else {
        await resolvePausedRequest(item.id, {
          action: "abort",
          reason: "Aborted by developer in Inspector",
        });
      }
      onResolved();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="space-y-3.5 rounded-2xl bg-warning-soft p-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="rounded-full bg-warning px-2 py-0.5 text-[10px] font-bold text-white dark:text-black">
            PAUSED · {phaseLabel(phase)}
          </span>
          <span class="font-mono text-xs font-semibold text-text-heading">{item.rule_name}</span>
        </div>
        <span
          class={`font-mono text-[11px] tabular-nums ${
            remainingSecs <= 30 ? "font-semibold text-destructive" : "text-text-secondary"
          }`}
        >
          {remainingSecs}s left
        </span>
      </div>

      {phase === "websocket" ? (
        <>
          <div class="flex items-center gap-2 font-mono text-xs text-text-secondary">
            <span>{item.ws_direction === "server_to_client" ? "← Server to Client" : "→ Client to Server"}</span>
            <span>·</span>
            <span>{item.ws_opcode ?? "text"}</span>
            <span>·</span>
            <span class="truncate text-text-heading">{item.path}</span>
          </div>
          <label class="block space-y-1">
            <span class="text-[11px] font-medium text-text-secondary">
              WebSocket Frame Payload
            </span>
            <textarea
              rows={3}
              value={wsPayload}
              onInput={(e) => {
                setWsPayload((e.target as HTMLTextAreaElement).value);
                setWsTouched(true);
              }}
              class="w-full rounded-xl bg-card p-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
            />
          </label>
          <div class="flex items-center justify-end gap-2 border-t border-border-subtle pt-3">
            <button
              type="button"
              disabled={busy}
              onClick={() => void act("abort")}
              class="h-8 rounded-xl bg-destructive-soft px-3 text-xs font-medium text-destructive transition-opacity hover:opacity-85"
            >
              Close Socket
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => void act("drop_ws")}
              class="h-8 rounded-xl bg-card px-3 text-xs font-medium text-text-heading transition-colors hover:bg-surface-hover"
            >
              Drop Frame
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => void act("continue_ws")}
              class="h-8 rounded-xl bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-opacity hover:opacity-90"
            >
              Forward Frame
            </button>
          </div>
        </>
      ) : phase === "response" ? (
        <>
          <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-[110px_1fr]">
            <label class="space-y-1">
              <span class="text-[11px] font-medium text-text-secondary">Status Code</span>
              <input
                type="number"
                value={resStatus}
                onInput={(e) => setResStatus(Number((e.target as HTMLInputElement).value) || 200)}
                class="h-8 w-full rounded-xl bg-card px-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              />
            </label>
            <div class="space-y-1">
              <span class="block text-[11px] font-medium text-text-secondary">Target Request</span>
              <div class="flex h-8 items-center truncate rounded-xl bg-card px-2.5 font-mono text-xs text-text-secondary">
                {item.method} {item.path}
              </div>
            </div>
          </div>

          {(item.response_body_truncated || item.response_body_is_binary) && !resBodyTouched && (
            <p class="rounded-xl bg-card px-3 py-2 text-[11px] text-text-secondary">
              {item.response_body_is_binary ? "Binary" : "Large"} response ({item.response_body_size_bytes ?? 0} bytes). Leave body untouched to preserve original bytes.
            </p>
          )}

          <label class="block space-y-1">
            <span class="text-[11px] font-medium text-text-secondary">
              Response Body (editable before returning to visitor)
            </span>
            <textarea
              rows={4}
              value={resBody}
              onInput={(e) => {
                setResBody((e.target as HTMLTextAreaElement).value);
                setResBodyTouched(true);
              }}
              class="w-full rounded-xl bg-card p-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
            />
          </label>

          <div class="flex items-center justify-end gap-2 border-t border-border-subtle pt-3">
            <button
              type="button"
              disabled={busy}
              onClick={() => void act("abort")}
              class="h-8 rounded-xl bg-destructive-soft px-3 text-xs font-medium text-destructive transition-opacity hover:opacity-85"
            >
              Abort
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => void act("continue_response")}
              class="h-8 rounded-xl bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-opacity hover:opacity-90"
            >
              Release Response
            </button>
          </div>
        </>
      ) : (
        <>
          <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-[110px_1fr]">
            <label class="space-y-1">
              <span class="text-[11px] font-medium text-text-secondary">Method</span>
              <input
                value={method}
                onInput={(e) => setMethod((e.target as HTMLInputElement).value)}
                class="h-8 w-full rounded-xl bg-card px-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              />
            </label>
            <label class="space-y-1">
              <span class="text-[11px] font-medium text-text-secondary">Request Path</span>
              <input
                value={path}
                onInput={(e) => setPath((e.target as HTMLInputElement).value)}
                class="h-8 w-full rounded-xl bg-card px-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              />
            </label>
          </div>

          {(item.body_truncated || item.body_is_binary) && !bodyTouched && (
            <p class="rounded-xl bg-card px-3 py-2 text-[11px] text-text-secondary">
              {item.body_is_binary ? "Binary" : "Large"} body ({item.body_size_bytes ?? 0} bytes). Leave untouched to preserve original bytes.
            </p>
          )}

          <label class="block space-y-1">
            <span class="text-[11px] font-medium text-text-secondary">
              Request Body (editable before forwarding)
            </span>
            <textarea
              rows={3}
              value={body}
              onInput={(e) => {
                setBody((e.target as HTMLTextAreaElement).value);
                setBodyTouched(true);
              }}
              class="w-full rounded-xl bg-card p-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
            />
          </label>

          <div class="flex flex-wrap items-end justify-between gap-3 border-t border-border-subtle pt-3">
            <div class="flex flex-wrap items-end gap-2">
              <label class="space-y-1">
                <span class="block text-[11px] font-medium text-text-secondary">Respond Status</span>
                <input
                  type="number"
                  value={respondStatus}
                  onInput={(e) => setRespondStatus(Number((e.target as HTMLInputElement).value) || 200)}
                  class="h-8 w-20 rounded-xl bg-card px-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
                />
              </label>
              <label class="space-y-1">
                <span class="block text-[11px] font-medium text-text-secondary">Response Body</span>
                <input
                  type="text"
                  value={respondBody}
                  onInput={(e) => setRespondBody((e.target as HTMLInputElement).value)}
                  class="h-8 w-44 rounded-xl bg-card px-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
                />
              </label>
            </div>
            <div class="flex flex-wrap items-center gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={() => void act("abort")}
                class="h-8 rounded-xl bg-destructive-soft px-3 text-xs font-medium text-destructive transition-opacity hover:opacity-85"
              >
                Abort
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => void act("respond")}
                class="h-8 rounded-xl bg-card px-3 text-xs font-medium text-text-heading transition-colors hover:bg-surface-hover"
              >
                Respond
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => void act("continue_and_break")}
                class="h-8 rounded-xl bg-card px-3 text-xs font-medium text-text-heading transition-colors hover:bg-surface-hover"
              >
                Forward &amp; Break Res
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => void act("continue")}
                class="h-8 rounded-xl bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-opacity hover:opacity-90"
              >
                Forward
              </button>
            </div>
          </div>
        </>
      )}
    </div>
  );
}

export function InterceptPanel({
  breakpoints,
  paused,
  mocks,
  globalEnabled,
  onGlobalEnabledChange,
  onRefresh,
}: InterceptPanelProps) {
  const [bpMethod, setBpMethod] = useState("POST");
  const [bpPhase, setBpPhase] = useState<BreakpointPhase>("request");
  const [bpPath, setBpPath] = useState("/webhooks/*");
  const [bpName, setBpName] = useState("");
  const [bpOneShot, setBpOneShot] = useState(false);

  const [mockMethod, setMockMethod] = useState("GET");
  const [mockPath, setMockPath] = useState("/api/mock/*");
  const [mockStatus, setMockStatus] = useState(200);
  const [mockDelay, setMockDelay] = useState(0);
  const [mockBody, setMockBody] = useState('{"ok":true}');

  const addBreakpoint = async (e: Event) => {
    e.preventDefault();
    if (!bpPath.trim()) return;
    await upsertBreakpointRule({
      id: "",
      name: bpName.trim(),
      enabled: true,
      method: bpPhase === "websocket" || bpMethod === "ANY" ? null : bpMethod,
      path_pattern: bpPath.trim(),
      phase: bpPhase,
      max_hits: bpOneShot ? 1 : null,
    });
    setBpName("");
    setBpOneShot(false);
    onRefresh();
  };

  const toggleGlobal = async () => {
    const next = await setBreakpointsGlobalStatus(!globalEnabled);
    onGlobalEnabledChange(next);
    onRefresh();
  };

  const handleResolveAll = async (abort: boolean) => {
    await resolveAllPausedRequests(abort);
    onRefresh();
  };

  const addMock = async (e: Event) => {
    e.preventDefault();
    if (!mockPath.trim()) return;
    await upsertMockRule({
      id: "",
      name: "",
      enabled: true,
      method: mockMethod === "ANY" ? null : mockMethod,
      path_pattern: mockPath.trim(),
      status: mockStatus,
      headers: [["content-type", "application/json"]],
      body: mockBody,
      delay_ms: mockDelay,
    });
    onRefresh();
  };

  return (
    <div class="grid h-full min-h-0 grid-cols-1 gap-4 overflow-y-auto p-4 lg:grid-cols-2">
      {/* Left column: Paused Queue + Breakpoint Rules */}
      <section class="flex flex-col gap-4 rounded-2xl bg-card p-5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <ShieldIcon class="size-4 text-text-heading dark:text-brand-accent" />
            <h2 class="text-[15px] font-semibold tracking-tight text-text-heading">
              Mid-Flight Breakpoints
            </h2>
          </div>
          <div class="flex items-center gap-2.5">
            <span class="rounded-full bg-surface-recessed px-2.5 py-0.5 font-mono text-[11px] text-text-secondary tabular-nums">
              {paused.length} paused · {breakpoints.length} rules
            </span>
            <label class="flex items-center gap-1.5 text-xs text-text-secondary">
              <span>{globalEnabled ? "Active" : "Muted"}</span>
              <ToggleSwitch
                checked={globalEnabled}
                label="Toggle all breakpoints"
                onChange={() => void toggleGlobal()}
              />
            </label>
          </div>
        </div>

        {!globalEnabled && (
          <div class="rounded-xl bg-surface-recessed px-3.5 py-2 text-xs text-text-secondary">
            All breakpoints are globally muted. Traffic passes straight through until re-enabled.
          </div>
        )}

        {paused.length > 0 && (
          <div class="space-y-3">
            {paused.length > 1 && (
              <div class="flex items-center justify-end gap-2">
                <button
                  type="button"
                  onClick={() => void handleResolveAll(true)}
                  class="h-7 rounded-lg bg-destructive-soft px-2.5 text-[11px] font-medium text-destructive transition-opacity hover:opacity-85"
                >
                  Drop All ({paused.length})
                </button>
                <button
                  type="button"
                  onClick={() => void handleResolveAll(false)}
                  class="h-7 rounded-lg bg-primary px-2.5 text-[11px] font-semibold text-primary-foreground transition-opacity hover:opacity-90"
                >
                  Forward All ({paused.length})
                </button>
              </div>
            )}
            {paused.map((item) => (
              <PausedCard key={item.id} item={item} onResolved={onRefresh} />
            ))}
          </div>
        )}

        <form onSubmit={(e) => void addBreakpoint(e)} class="space-y-3 rounded-2xl bg-card-nested p-4">
          <div class="flex items-center justify-between gap-2">
            <div class="text-xs font-semibold text-text-heading">Add Breakpoint Rule</div>
            <label class="flex cursor-pointer items-center gap-1.5 text-[11px] text-text-secondary">
              <input
                type="checkbox"
                checked={bpOneShot}
                onChange={(e) => setBpOneShot((e.target as HTMLInputElement).checked)}
                class="rounded"
              />
              One-shot (auto-disable after 1 hit)
            </label>
          </div>
          <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-[110px_100px_1fr]">
            <label class="space-y-1">
              <span class="text-[11px] font-medium text-text-secondary">Phase</span>
              <select
                value={bpPhase}
                onChange={(e) => setBpPhase((e.target as HTMLSelectElement).value as BreakpointPhase)}
                class="h-9 w-full rounded-xl bg-input px-2.5 text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              >
                <option value="request">Request</option>
                <option value="response">Response</option>
                <option value="both">Both</option>
                <option value="websocket">WebSocket</option>
              </select>
            </label>
            <label class="space-y-1">
              <span class="text-[11px] font-medium text-text-secondary">Method</span>
              <select
                value={bpMethod}
                disabled={bpPhase === "websocket"}
                onChange={(e) => setBpMethod((e.target as HTMLSelectElement).value)}
                class="h-9 w-full rounded-xl bg-input px-2.5 font-mono text-xs text-text-heading disabled:opacity-50 focus:ring-2 focus:ring-ring focus:outline-none"
              >
                {["ANY", "GET", "POST", "PUT", "PATCH", "DELETE"].map((m) => (
                  <option key={m} value={m}>
                    {m}
                  </option>
                ))}
              </select>
            </label>
            <label class="space-y-1">
              <span class="text-[11px] font-medium text-text-secondary">Path Pattern</span>
              <input
                type="text"
                value={bpPath}
                onInput={(e) => setBpPath((e.target as HTMLInputElement).value)}
                placeholder="/webhooks/*"
                class="h-9 w-full rounded-xl bg-input px-3 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              />
            </label>
          </div>
          <div class="flex items-end gap-2.5">
            <label class="flex-1 space-y-1">
              <span class="text-[11px] font-medium text-text-secondary">Rule Label (optional)</span>
              <input
                type="text"
                value={bpName}
                onInput={(e) => setBpName((e.target as HTMLInputElement).value)}
                placeholder="Pause Stripe webhooks"
                class="h-9 w-full rounded-xl bg-input px-3 text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              />
            </label>
            <button
              type="submit"
              class="inline-flex h-9 items-center gap-1.5 rounded-xl bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-opacity hover:opacity-90"
            >
              <PlusIcon class="size-3.5" /> Add Rule
            </button>
          </div>
        </form>

        <div class="divide-y divide-border-subtle overflow-hidden rounded-2xl bg-card-nested">
          {breakpoints.length === 0 ? (
            <p class="px-4 py-5 text-xs text-text-muted">
              No breakpoint rules configured. Add a rule above to pause matching requests mid-flight.
            </p>
          ) : (
            breakpoints.map((rule) => {
              const exhausted =
                rule.max_hits != null && (rule.hit_count ?? 0) >= rule.max_hits;
              return (
                <div key={rule.id} class="flex items-center justify-between gap-3 px-4 py-3 text-xs">
                  <div class="min-w-0 space-y-0.5">
                    <div class="flex flex-wrap items-center gap-1.5">
                      <span
                        class={`rounded-md px-1.5 py-0.5 font-mono text-[10px] font-semibold ${phaseBadgeClass(rule.phase)}`}
                      >
                        {phaseLabel(rule.phase)}
                      </span>
                      {rule.phase !== "websocket" && (
                        <span class="rounded-md bg-surface-recessed px-1.5 py-0.5 font-mono text-[10.5px] font-semibold text-text-secondary">
                          {rule.method || "ANY"}
                        </span>
                      )}
                      <span class="truncate font-mono font-medium text-text-heading">
                        {rule.path_pattern}
                      </span>
                      {rule.max_hits != null && (
                        <span class="rounded-md bg-surface-recessed px-1.5 py-0.5 font-mono text-[10px] text-text-secondary tabular-nums">
                          {rule.hit_count ?? 0}/{rule.max_hits}
                        </span>
                      )}
                    </div>
                    {rule.name && <p class="text-[11px] text-text-secondary">{rule.name}</p>}
                  </div>
                  <div class="flex shrink-0 items-center gap-2">
                    {exhausted && (
                      <button
                        type="button"
                        onClick={() => void resetBreakpointHits(rule.id).then(onRefresh)}
                        class="rounded-lg bg-surface-recessed px-2 py-1 text-[11px] font-medium text-text-heading transition-colors hover:bg-surface-hover"
                      >
                        Re-arm
                      </button>
                    )}
                    <ToggleSwitch
                      checked={rule.enabled}
                      label={`Toggle breakpoint ${rule.path_pattern}`}
                      onChange={() =>
                        void upsertBreakpointRule({ ...rule, enabled: !rule.enabled }).then(onRefresh)
                      }
                    />
                    <button
                      type="button"
                      aria-label={`Delete breakpoint ${rule.path_pattern}`}
                      onClick={() => void deleteBreakpointRule(rule.id).then(onRefresh)}
                      class="rounded-lg p-1.5 text-text-muted transition-colors hover:bg-surface-hover hover:text-destructive"
                    >
                      <TrashIcon class="size-3.5" />
                    </button>
                  </div>
                </div>
              );
            })
          )}
        </div>
      </section>

      {/* Right column: Local Mock Rules */}
      <section class="flex flex-col gap-4 rounded-2xl bg-card p-5">
        <div class="flex items-center justify-between gap-2">
          <h2 class="text-[15px] font-semibold tracking-tight text-text-heading">
            Local Mock Rules
          </h2>
          <span class="rounded-full bg-surface-recessed px-2.5 py-0.5 font-mono text-[11px] text-text-secondary tabular-nums">
            {mocks.length} configured
          </span>
        </div>

        <form onSubmit={(e) => void addMock(e)} class="space-y-3 rounded-2xl bg-card-nested p-4">
          <div class="text-xs font-semibold text-text-heading">Add Mock Response</div>
          <div class="grid grid-cols-2 gap-2.5 sm:grid-cols-[100px_1fr_84px_84px]">
            <label class="space-y-1">
              <span class="text-[11px] font-medium text-text-secondary">Method</span>
              <select
                value={mockMethod}
                onChange={(e) => setMockMethod((e.target as HTMLSelectElement).value)}
                class="h-9 w-full rounded-xl bg-input px-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              >
                {["ANY", "GET", "POST", "PUT", "PATCH", "DELETE"].map((m) => (
                  <option key={m} value={m}>
                    {m}
                  </option>
                ))}
              </select>
            </label>
            <label class="space-y-1">
              <span class="text-[11px] font-medium text-text-secondary">Path Pattern</span>
              <input
                type="text"
                value={mockPath}
                onInput={(e) => setMockPath((e.target as HTMLInputElement).value)}
                placeholder="/api/mock/*"
                class="h-9 w-full rounded-xl bg-input px-3 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              />
            </label>
            <label class="space-y-1">
              <span class="text-[11px] font-medium text-text-secondary">Status</span>
              <input
                type="number"
                value={mockStatus}
                onInput={(e) => setMockStatus(Number((e.target as HTMLInputElement).value) || 200)}
                class="h-9 w-full rounded-xl bg-input px-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              />
            </label>
            <label class="space-y-1">
              <span class="text-[11px] font-medium text-text-secondary">Delay (ms)</span>
              <input
                type="number"
                value={mockDelay}
                onInput={(e) => setMockDelay(Number((e.target as HTMLInputElement).value) || 0)}
                class="h-9 w-full rounded-xl bg-input px-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
              />
            </label>
          </div>
          <label class="block space-y-1">
            <span class="text-[11px] font-medium text-text-secondary">Response Body (JSON)</span>
            <textarea
              rows={3}
              value={mockBody}
              onInput={(e) => setMockBody((e.target as HTMLTextAreaElement).value)}
              placeholder='{"status":"mocked"}'
              class="w-full rounded-xl bg-input p-2.5 font-mono text-xs text-text-heading focus:ring-2 focus:ring-ring focus:outline-none"
            />
          </label>
          <div class="flex justify-end">
            <button
              type="submit"
              class="inline-flex h-9 items-center gap-1.5 rounded-xl bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-opacity hover:opacity-90"
            >
              <PlusIcon class="size-3.5" /> Add Mock
            </button>
          </div>
        </form>

        <div class="divide-y divide-border-subtle overflow-hidden rounded-2xl bg-card-nested">
          {mocks.length === 0 ? (
            <p class="px-4 py-5 text-xs text-text-muted">
              No mock rules configured. Matching requests return your custom response immediately before hitting localhost.
            </p>
          ) : (
            mocks.map((rule) => (
              <div key={rule.id} class="flex items-center justify-between gap-3 px-4 py-3 text-xs">
                <div class="min-w-0 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="rounded-md bg-surface-recessed px-1.5 py-0.5 font-mono text-[10.5px] font-semibold text-text-secondary">
                      {rule.method || "ANY"}
                    </span>
                    <span class="truncate font-mono font-medium text-text-heading">
                      {rule.path_pattern}
                    </span>
                    <span class="rounded-md bg-success-soft px-1.5 py-0.5 font-mono text-[10.5px] font-semibold text-success">
                      {rule.status}
                    </span>
                    {rule.delay_ms > 0 && (
                      <span class="font-mono text-[10.5px] text-text-muted">
                        +{rule.delay_ms}ms
                      </span>
                    )}
                  </div>
                  <p class="truncate font-mono text-[11px] text-text-secondary">{rule.body}</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <ToggleSwitch
                    checked={rule.enabled}
                    label={`Toggle mock ${rule.path_pattern}`}
                    onChange={() =>
                      void upsertMockRule({ ...rule, enabled: !rule.enabled }).then(onRefresh)
                    }
                  />
                  <button
                    type="button"
                    aria-label={`Delete mock ${rule.path_pattern}`}
                    onClick={() => void deleteMockRule(rule.id).then(onRefresh)}
                    class="rounded-lg p-1.5 text-text-muted transition-colors hover:bg-surface-hover hover:text-destructive"
                  >
                    <TrashIcon class="size-3.5" />
                  </button>
                </div>
              </div>
            ))
          )}
        </div>
      </section>
    </div>
  );
}
