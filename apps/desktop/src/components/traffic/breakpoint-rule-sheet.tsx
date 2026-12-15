import { useEffect, useMemo, useState } from "react";
import {
  FunnelIcon,
  LightningIcon,
  PlusIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type {
  BreakpointCondition,
  BreakpointPhase,
  BreakpointRule,
  ConditionOperator,
  ConditionTarget,
  ManagedTunnel,
  PathMatchMode,
  RuleMatchPreview,
  TimeoutAction,
  WsDirectionFilter,
} from "@telpora/shared";
import {
  AlertBanner,
  Badge,
  Button,
  Disclosure,
  Input,
  InputGroup,
  InputGroupActions,
  MethodBadge,
  NumberInput,
  SegmentedControl,
  SelectInput,
  SettingRow,
  Sheet,
  Switch,
  TextInput,
  toast,
} from "@telpora/ui";
import { ipc } from "../../lib/ipc";

const HTTP_METHOD_OPTIONS = [
  { value: "*", label: "Any Method" },
  { value: "GET", label: "GET" },
  { value: "POST", label: "POST" },
  { value: "PUT", label: "PUT" },
  { value: "PATCH", label: "PATCH" },
  { value: "DELETE", label: "DELETE" },
];

const PATH_MODE_OPTIONS: Array<{ value: PathMatchMode; label: string }> = [
  { value: "glob", label: "Glob (*)" },
  { value: "prefix", label: "Prefix" },
  { value: "exact", label: "Exact" },
  { value: "regex", label: "Regex" },
];

const TARGET_OPTIONS: Array<{ value: ConditionTarget; label: string }> = [
  { value: "header", label: "Header" },
  { value: "query_param", label: "Query Param" },
  { value: "body", label: "Body" },
  { value: "json_path", label: "JSON Path" },
  { value: "status_code", label: "Status Code" },
  { value: "host", label: "Host" },
];

const OPERATOR_OPTIONS: Array<{ value: ConditionOperator; label: string }> = [
  { value: "contains", label: "contains" },
  { value: "equals", label: "equals" },
  { value: "not_equals", label: "not equals" },
  { value: "not_contains", label: "not contains" },
  { value: "exists", label: "exists" },
  { value: "not_exists", label: "not exists" },
  { value: "regex", label: "matches regex" },
];

const WS_DIR_OPTIONS: Array<{ value: WsDirectionFilter; label: string }> = [
  { value: "both", label: "Both Directions" },
  { value: "client_to_server", label: "Client → Server" },
  { value: "server_to_client", label: "Server → Client" },
];

function applyQuickFilterClient(expr: string): Partial<BreakpointRule> | null {
  const tokens = expr.match(/(?:[^\s"']+|"[^"]*"|'[^']*')+/g) ?? [];
  if (tokens.length === 0) return null;
  const conditions: BreakpointCondition[] = [];
  const patch: Partial<BreakpointRule> = {};
  const unquote = (s: string) => s.replace(/^["']|["']$/g, "");

  for (const raw of tokens) {
    const colon = raw.indexOf(":");
    if (colon > 0) {
      const key = raw.slice(0, colon).toLowerCase();
      const val = unquote(raw.slice(colon + 1));
      if (key === "method" || key === "m") patch.method = val.toUpperCase();
      else if (key === "path" || key === "u") {
        patch.path_pattern = val;
        patch.path_match_mode = "glob";
      } else if (key === "regex" || key === "re") {
        patch.path_pattern = val;
        patch.path_match_mode = "regex";
      } else if (key === "phase") {
        const p = val.toLowerCase();
        if (p === "req" || p === "request") patch.phase = "request";
        else if (p === "res" || p === "response") patch.phase = "response";
        else if (p === "both") patch.phase = "both";
        else if (p === "ws" || p === "websocket") patch.phase = "websocket";
      } else if (key === "host") {
        conditions.push({ target: "host", operator: "contains", value: val });
      } else if (key === "status" || key === "s") {
        if (!patch.phase) patch.phase = "response";
        conditions.push({ target: "status_code", operator: "equals", value: val });
      } else if (key === "header" || key === "h") {
        const eq = val.indexOf("=");
        if (eq > 0) {
          conditions.push({
            target: "header",
            name: val.slice(0, eq),
            operator: "contains",
            value: unquote(val.slice(eq + 1)),
          });
        } else {
          conditions.push({ target: "header", name: val, operator: "exists" });
        }
      } else if (key === "query" || key === "q") {
        const eq = val.indexOf("=");
        if (eq > 0) {
          conditions.push({
            target: "query_param",
            name: val.slice(0, eq),
            operator: "equals",
            value: unquote(val.slice(eq + 1)),
          });
        } else {
          conditions.push({ target: "query_param", name: val, operator: "exists" });
        }
      } else if (key === "body" || key === "b") {
        conditions.push({ target: "body", operator: "contains", value: val });
      } else if (key === "json" || key === "jq") {
        const eq = val.indexOf("=");
        if (eq > 0) {
          conditions.push({
            target: "json_path",
            name: val.slice(0, eq),
            operator: "equals",
            value: unquote(val.slice(eq + 1)),
          });
        } else {
          conditions.push({ target: "json_path", name: val, operator: "exists" });
        }
      } else if (key === "oneshot" && ["true", "1", "yes"].includes(val.toLowerCase())) {
        patch.max_hits = 1;
      }
    } else {
      const upper = raw.toUpperCase();
      if (["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "HEAD"].includes(upper)) {
        patch.method = upper;
      } else if (raw.startsWith("/") || raw.includes("*")) {
        patch.path_pattern = raw;
      }
    }
  }
  if (conditions.length > 0) patch.conditions = conditions;
  return patch;
}

export interface BreakpointRuleSheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  editingRule: BreakpointRule | null;
  tunnels: ManagedTunnel[];
  onSaved: () => void;
}

export function BreakpointRuleSheet({
  open,
  onOpenChange,
  editingRule,
  tunnels,
  onSaved,
}: BreakpointRuleSheetProps) {
  const [name, setName] = useState("");
  const [phase, setPhase] = useState<BreakpointPhase>("request");
  const [wsDirection, setWsDirection] = useState<WsDirectionFilter>("both");
  const [scopeKey, setScopeKey] = useState<string>("");
  const [method, setMethod] = useState<string>("*");
  const [pathPattern, setPathPattern] = useState("/api/*");
  const [pathMatchMode, setPathMatchMode] = useState<PathMatchMode>("glob");
  const [conditions, setConditions] = useState<BreakpointCondition[]>([]);
  const [skipBinary, setSkipBinary] = useState(false);
  const [oneShot, setOneShot] = useState(false);
  const [maxHits, setMaxHits] = useState<number | "">("");
  const [timeoutSecs, setTimeoutSecs] = useState<number | "">(300);
  const [timeoutAction, setTimeoutAction] = useState<TimeoutAction>("continue");
  const [quickExpr, setQuickExpr] = useState("");

  const [saving, setSaving] = useState(false);
  const [preview, setPreview] = useState<RuleMatchPreview | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    if (editingRule) {
      setName(editingRule.name);
      setPhase(editingRule.phase ?? "request");
      setWsDirection(editingRule.ws_direction ?? "both");
      setScopeKey(editingRule.scope_key ?? "");
      setMethod(editingRule.method ?? "*");
      setPathPattern(editingRule.path_pattern);
      setPathMatchMode(editingRule.path_match_mode ?? "glob");
      setConditions(editingRule.conditions ?? []);
      setSkipBinary(Boolean(editingRule.skip_binary_assets));
      setOneShot(editingRule.max_hits === 1);
      setMaxHits(editingRule.max_hits ?? "");
      setTimeoutSecs(editingRule.timeout_secs ?? 300);
      setTimeoutAction(editingRule.timeout_action ?? "continue");
    } else {
      setName("");
      setPhase("request");
      setWsDirection("both");
      setScopeKey("");
      setMethod("*");
      setPathPattern("/webhooks/*");
      setPathMatchMode("glob");
      setConditions([]);
      setSkipBinary(false);
      setOneShot(false);
      setMaxHits("");
      setTimeoutSecs(300);
      setTimeoutAction("continue");
    }
    setQuickExpr("");
    setPreviewError(null);
  }, [open, editingRule]);

  const draftRule = useMemo<BreakpointRule>(
    () => ({
      id: editingRule?.id ?? "",
      name:
        name.trim() ||
        (phase === "websocket"
          ? `WS ${pathPattern.trim() || "*"}`
          : `${method === "*" ? "ANY" : method} ${pathPattern.trim() || "*"}`),
      enabled: editingRule?.enabled ?? true,
      phase,
      ws_direction: wsDirection,
      scope_key: scopeKey || null,
      method: phase === "websocket" || method === "*" ? null : method,
      path_pattern: pathPattern.trim() || "*",
      path_match_mode: pathMatchMode,
      conditions,
      skip_binary_assets: skipBinary,
      max_hits: oneShot ? 1 : typeof maxHits === "number" && maxHits > 0 ? maxHits : null,
      hit_count: editingRule?.hit_count ?? 0,
      timeout_secs: typeof timeoutSecs === "number" && timeoutSecs >= 5 ? timeoutSecs : 300,
      timeout_action: timeoutAction,
    }),
    [
      editingRule,
      name,
      phase,
      wsDirection,
      scopeKey,
      method,
      pathPattern,
      pathMatchMode,
      conditions,
      skipBinary,
      oneShot,
      maxHits,
      timeoutSecs,
      timeoutAction,
    ],
  );

  // Debounced Live Rule Match Preview against captured traffic
  useEffect(() => {
    if (!open) return;
    const timer = window.setTimeout(() => {
      void ipc
        .previewBreakpointRule(draftRule)
        .then((res) => {
          setPreview(res);
          setPreviewError(null);
        })
        .catch((err) => {
          setPreview(null);
          setPreviewError(err instanceof Error ? err.message : String(err));
        });
    }, 220);
    return () => window.clearTimeout(timer);
  }, [open, draftRule]);

  const handleApplyQuickFilter = () => {
    const patch = applyQuickFilterClient(quickExpr);
    if (!patch) return;
    if (patch.phase) setPhase(patch.phase);
    if (patch.method) setMethod(patch.method);
    if (patch.path_pattern) setPathPattern(patch.path_pattern);
    if (patch.path_match_mode) setPathMatchMode(patch.path_match_mode);
    if (patch.conditions) setConditions(patch.conditions);
    if (patch.max_hits === 1) {
      setOneShot(true);
      setMaxHits(1);
    }
    toast.success("Applied quick filter");
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      await ipc.upsertBreakpointRule(draftRule);
      onOpenChange(false);
      onSaved();
      toast.success(editingRule ? "Breakpoint updated" : "Breakpoint created");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const tunnelOptions = [
    { value: "", label: "All Tunnels" },
    ...tunnels.map((t) => ({
      value: t.scope_key,
      label: `${t.name} (${t.local_target})`,
    })),
  ];

  return (
    <Sheet
      open={open}
      onOpenChange={onOpenChange}
      size="lg"
      title={editingRule ? "Edit Breakpoint Rule" : "New Breakpoint Rule"}
      description="Pause matching HTTP requests, responses, or WebSocket frames for live inspection and editing."
      footer={
        <div className="flex w-full items-center justify-between gap-3">
          <div className="min-w-0 text-xs">
            {previewError ? (
              <span className="text-destructive">{previewError}</span>
            ) : preview ? (
              <span className="text-text-secondary">
                Matches{" "}
                <strong className="font-semibold text-text-heading tabular-nums">
                  {preview.matched_count}
                </strong>{" "}
                of {preview.total_count} captured
              </span>
            ) : null}
          </div>
          <div className="flex items-center gap-2">
            <Button variant="ghost" size="sm" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button
              size="sm"
              disabled={saving || Boolean(previewError)}
              onClick={() => void handleSave()}
            >
              {saving ? "Saving…" : editingRule ? "Save Changes" : "Create Breakpoint"}
            </Button>
          </div>
        </div>
      }
    >
      <div className="space-y-5">
        {/* Quick Filter Expression Bar */}
        <div className="space-y-1.5">
          <label className="text-xs font-medium text-text-secondary">
            Quick Filter (optional)
          </label>
          <InputGroup size="sm">
            <Input
              value={quickExpr}
              onChange={(e) => setQuickExpr(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  handleApplyQuickFilter();
                }
              }}
              placeholder="e.g. POST /webhooks/* status:5xx json:$.type=invoice.failed oneshot:true"
              className="font-mono text-xs"
            />
            <InputGroupActions>
              <Button
                type="button"
                size="xs"
                variant="secondary"
                disabled={!quickExpr.trim()}
                onClick={handleApplyQuickFilter}
              >
                <LightningIcon size={12} />
                Apply
              </Button>
            </InputGroupActions>
          </InputGroup>
        </div>

        {/* Interception Phase */}
        <div className="space-y-2">
          <label className="text-[13px] font-medium text-text-title">Intercept Phase</label>
          <SegmentedControl<BreakpointPhase>
            fullWidth
            size="sm"
            ariaLabel="Breakpoint phase"
            value={phase}
            onValueChange={setPhase}
            options={[
              { value: "request", label: "Request" },
              { value: "response", label: "Response" },
              { value: "both", label: "Both" },
              { value: "websocket", label: "WebSocket" },
            ]}
          />
          {phase === "websocket" ? (
            <div className="pt-1">
              <SelectInput
                label="WebSocket Direction"
                hint="Applies to new WebSocket connections established while this rule is active."
                value={wsDirection}
                onChange={(v) => setWsDirection(v as WsDirectionFilter)}
                options={WS_DIR_OPTIONS}
              />
            </div>
          ) : null}
        </div>

        {/* Core Route Targeting */}
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <TextInput
            label="Rule Name"
            optional
            placeholder="Auto-generated from route"
            value={name}
            onChange={setName}
          />
          <SelectInput
            label="Tunnel"
            value={scopeKey}
            onChange={setScopeKey}
            options={tunnelOptions}
          />
        </div>

        <div className="grid grid-cols-1 gap-3 sm:grid-cols-[130px_1fr_130px]">
          {phase !== "websocket" ? (
            <SelectInput
              label="Method"
              value={method}
              onChange={setMethod}
              options={HTTP_METHOD_OPTIONS}
            />
          ) : (
            <TextInput label="Protocol" value="WS" onChange={() => {}} disabled />
          )}
          <TextInput
            label="Path Pattern"
            placeholder={pathMatchMode === "regex" ? "^/api/v\\d+/orders$" : "/webhooks/*"}
            value={pathPattern}
            onChange={setPathPattern}
          />
          <SelectInput
            label="Match Mode"
            value={pathMatchMode}
            onChange={(v) => setPathMatchMode(v as PathMatchMode)}
            options={PATH_MODE_OPTIONS}
          />
        </div>

        {previewError ? <AlertBanner variant="destructive" title={previewError} /> : null}

        {/* Composable Conditions Builder */}
        <div className="space-y-2.5">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5 text-[13px] font-medium text-text-title">
              <FunnelIcon size={14} weight="duotone" className="text-text-muted" />
              <span>Conditions</span>
              {conditions.length > 0 ? (
                <Badge variant="secondary" className="font-mono text-[10.5px]">
                  ALL ({conditions.length})
                </Badge>
              ) : null}
            </div>
            <Button
              size="xs"
              variant="outline"
              onClick={() =>
                setConditions((prev) => [
                  ...prev,
                  {
                    target: phase === "response" ? "status_code" : "header",
                    name: phase === "response" ? undefined : "x-webhook-event",
                    operator: phase === "response" ? "equals" : "contains",
                    value: phase === "response" ? "5xx" : "",
                  },
                ])
              }
            >
              <PlusIcon size={12} />
              Add Condition
            </Button>
          </div>

          {conditions.length > 0 ? (
            <div className="space-y-2">
              {conditions.map((cond, idx) => {
                const needsName =
                  cond.target === "header" ||
                  cond.target === "query_param" ||
                  cond.target === "json_path";
                const needsValue =
                  cond.operator !== "exists" && cond.operator !== "not_exists";
                return (
                  <div
                    key={idx}
                    className="grid grid-cols-1 gap-2 rounded-xl bg-card-nested p-3 sm:grid-cols-[125px_1fr_115px_1fr_32px] sm:items-center"
                  >
                    <SelectInput
                      value={cond.target}
                      onChange={(v) =>
                        setConditions((prev) =>
                          prev.map((c, i) =>
                            i === idx ? { ...c, target: v as ConditionTarget } : c,
                          ),
                        )
                      }
                      options={TARGET_OPTIONS}
                    />
                    {needsName ? (
                      <TextInput
                        placeholder={
                          cond.target === "json_path"
                            ? "$.data.status"
                            : cond.target === "query_param"
                              ? "mode"
                              : "x-stripe-sig"
                        }
                        value={cond.name ?? ""}
                        onChange={(v) =>
                          setConditions((prev) =>
                            prev.map((c, i) => (i === idx ? { ...c, name: v } : c)),
                          )
                        }
                      />
                    ) : (
                      <span className="hidden text-center text-[11px] text-text-hint sm:block">
                        —
                      </span>
                    )}
                    <SelectInput
                      value={cond.operator}
                      onChange={(v) =>
                        setConditions((prev) =>
                          prev.map((c, i) =>
                            i === idx ? { ...c, operator: v as ConditionOperator } : c,
                          ),
                        )
                      }
                      options={OPERATOR_OPTIONS}
                    />
                    {needsValue ? (
                      <TextInput
                        placeholder={cond.target === "status_code" ? "5xx or 422" : "Value…"}
                        value={cond.value ?? ""}
                        onChange={(v) =>
                          setConditions((prev) =>
                            prev.map((c, i) => (i === idx ? { ...c, value: v } : c)),
                          )
                        }
                      />
                    ) : (
                      <span className="hidden text-center text-[11px] text-text-hint sm:block">
                        —
                      </span>
                    )}
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      title="Remove condition"
                      className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                      onClick={() => setConditions((prev) => prev.filter((_, i) => i !== idx))}
                    >
                      <TrashIcon size={14} />
                    </Button>
                  </div>
                );
              })}
            </div>
          ) : (
            <p className="rounded-xl bg-card-nested px-3.5 py-2.5 text-xs text-text-secondary">
              No extra conditions. Every request matching the route above will pause.
            </p>
          )}
        </div>

        {/* Live Match Preview Samples */}
        {preview && preview.samples.length > 0 ? (
          <Disclosure summary={`Preview matched traffic (${preview.matched_count} recent)`}>
            <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
              {preview.samples.map((s) => (
                <div
                  key={s.id}
                  className="flex items-center justify-between gap-2 px-3 py-2 font-mono text-[11px]"
                >
                  <div className="flex min-w-0 items-center gap-2">
                    <MethodBadge method={s.method} />
                    <span className="truncate text-text-heading">{s.path}</span>
                  </div>
                  <span className="shrink-0 text-text-muted tabular-nums">{s.status}</span>
                </div>
              ))}
            </div>
          </Disclosure>
        ) : null}

        {/* Lifecycle & Safety */}
        <div className="divide-y divide-border-subtle overflow-hidden rounded-xl bg-card-nested">
          <SettingRow
            title="One-Shot (Pause next 1 match only)"
            description="Automatically disables this rule after pausing one matching event."
            control={
              <Switch
                checked={oneShot}
                onCheckedChange={(checked) => {
                  setOneShot(checked);
                  setMaxHits(checked ? 1 : "");
                }}
              />
            }
          />
          {phase !== "websocket" ? (
            <SettingRow
              title="Skip Static Assets & Binary Files"
              description="Ignore images, fonts, CSS, and binary streams on broad path patterns."
              control={<Switch checked={skipBinary} onCheckedChange={setSkipBinary} />}
            />
          ) : null}
          <div className="grid grid-cols-1 gap-3 p-4 sm:grid-cols-3">
            <NumberInput
              label="Max Hits"
              optional
              min={1}
              placeholder="Unlimited"
              disabled={oneShot}
              value={oneShot ? 1 : maxHits}
              onChange={setMaxHits}
            />
            <NumberInput
              label="Timeout (sec)"
              min={5}
              max={3600}
              placeholder="300"
              value={timeoutSecs}
              onChange={setTimeoutSecs}
            />
            <SelectInput
              label="On Timeout"
              value={timeoutAction}
              onChange={(v) => setTimeoutAction(v as TimeoutAction)}
              options={[
                { value: "continue", label: "Auto-Forward" },
                { value: "abort", label: "Abort (504)" },
              ]}
            />
          </div>
        </div>
      </div>
    </Sheet>
  );
}
