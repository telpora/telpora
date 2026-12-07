import { useState } from "react";
import {
  PlusIcon,
  ShieldIcon,
  SparkleIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type {
  AiCopilotConfig,
  BreakpointRule,
  MockRule,
  PausedRequest,
} from "@telpora/shared";
import {
  Badge,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  CodeInput,
  Modal,
  NumberInput,
  PageHeader,
  SelectInput,
  StatusBadge,
  TextInput,
  toast,
} from "@telpora/ui";
import { decodeUtf8Bytes, encodeUtf8Bytes } from "../lib/format";
import { ipc } from "../lib/ipc";

interface InterceptPageProps {
  breakpoints: BreakpointRule[];
  paused: PausedRequest[];
  mocks: MockRule[];
  aiConfig: AiCopilotConfig | null;
  onRefresh: () => void;
}

function PausedItemCard({
  item,
  onDone,
}: {
  item: PausedRequest;
  onDone: () => void;
}) {
  const [method, setMethod] = useState(item.method);
  const [path, setPath] = useState(item.path);
  const [body, setBody] = useState(() => decodeUtf8Bytes(item.body));
  const [respStatus, setRespStatus] = useState<number | "">(200);
  const [respBody, setRespBody] = useState('{"intercepted":true}');
  const [busy, setBusy] = useState(false);

  const resolve = async (mode: "continue" | "respond" | "abort") => {
    setBusy(true);
    try {
      if (mode === "continue") {
        await ipc.resolvePausedRequest(item.id, {
          action: "continue",
          method,
          path,
          headers: item.headers,
          body: encodeUtf8Bytes(body),
        });
      } else if (mode === "respond") {
        await ipc.resolvePausedRequest(item.id, {
          action: "respond",
          status: typeof respStatus === "number" ? respStatus : 200,
          headers: [["content-type", "application/json"]],
          body: encodeUtf8Bytes(respBody),
        });
      } else {
        await ipc.resolvePausedRequest(item.id, {
          action: "abort",
          reason: "Aborted in Desktop Intercept",
        });
      }
      toast.success(`Resolved paused request (${mode})`);
      onDone();
    } catch (err) {
      toast.error((err as Error).message || String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Card className="border-warning/50 bg-warning/5">
      <CardHeader className="pb-2">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <StatusBadge status="warning" label="PAUSED" pulse />
            <CardTitle className="font-mono text-sm">{item.rule_name}</CardTitle>
          </div>
          <Badge variant="outline" className="font-mono text-[10px]">
            {item.scope_key}
          </Badge>
        </div>
      </CardHeader>
      <CardContent className="space-y-3">
        <div className="grid grid-cols-[110px_1fr] gap-2">
          <TextInput label="Method" value={method} onChange={setMethod} />
          <TextInput label="Path" value={path} onChange={setPath} />
        </div>
        <CodeInput label="Request Body" value={body} onChange={setBody} rows={4} />
        <div className="grid grid-cols-[110px_1fr] gap-2">
          <NumberInput
            label="Respond Status"
            value={respStatus}
            onChange={setRespStatus}
          />
          <TextInput
            label="Synthetic Response Body"
            value={respBody}
            onChange={setRespBody}
          />
        </div>
        <div className="flex justify-end gap-2">
          <Button
            size="sm"
            variant="destructive"
            disabled={busy}
            onClick={() => void resolve("abort")}
          >
            Abort
          </Button>
          <Button
            size="sm"
            variant="outline"
            disabled={busy}
            onClick={() => void resolve("respond")}
          >
            Synthetic Respond
          </Button>
          <Button
            size="sm"
            disabled={busy}
            onClick={() => void resolve("continue")}
          >
            Forward to Localhost
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}

export function InterceptPage({
  breakpoints,
  paused,
  mocks,
  aiConfig,
  onRefresh,
}: InterceptPageProps) {
  const [bpMethod, setBpMethod] = useState("POST");
  const [bpPath, setBpPath] = useState("/webhooks/*");
  const [bpName, setBpName] = useState("");

  const [mockMethod, setMockMethod] = useState("GET");
  const [mockPath, setMockPath] = useState("/api/mock/*");
  const [mockStatus, setMockStatus] = useState<number | "">(200);
  const [mockDelay, setMockDelay] = useState<number | "">(0);
  const [mockBody, setMockBody] = useState('{"ok":true}');

  const [aiModalOpen, setAiModalOpen] = useState(false);
  const [aiPrompt, setAiPrompt] = useState("");
  const [aiBusy, setAiBusy] = useState(false);

  const createBreakpoint = async () => {
    if (!bpPath.trim()) return;
    try {
      await ipc.upsertBreakpointRule({
        id: "",
        name: bpName.trim(),
        enabled: true,
        method: bpMethod === "ANY" ? null : bpMethod,
        path_pattern: bpPath.trim(),
      });
      setBpName("");
      toast.success("Breakpoint rule added");
      onRefresh();
    } catch (err) {
      toast.error(String(err));
    }
  };

  const createMock = async () => {
    if (!mockPath.trim()) return;
    try {
      await ipc.upsertMockRule({
        id: "",
        name: "",
        enabled: true,
        method: mockMethod === "ANY" ? null : mockMethod,
        path_pattern: mockPath.trim(),
        status: typeof mockStatus === "number" ? mockStatus : 200,
        headers: [["content-type", "application/json"]],
        body: mockBody,
        delay_ms: typeof mockDelay === "number" ? mockDelay : 0,
      });
      toast.success("Local mock rule saved");
      onRefresh();
    } catch (err) {
      toast.error(String(err));
    }
  };

  const runAiGenerateMock = async () => {
    if (!aiPrompt.trim()) return;
    setAiBusy(true);
    try {
      const rule = await ipc.aiGenerateMock(aiPrompt.trim());
      await ipc.upsertMockRule(rule);
      setAiModalOpen(false);
      setAiPrompt("");
      toast.success(`AI created mock rule '${rule.name || rule.path_pattern}'`);
      onRefresh();
    } catch (err) {
      toast.error(String(err));
    } finally {
      setAiBusy(false);
    }
  };

  return (
    <div className="space-y-6">
      <PageHeader
        title="Intercept & Local Mocks"
        description="Pause live incoming requests mid-flight to mutate headers/body, or short-circuit routes with deterministic local mock responses."
        actions={
          aiConfig?.enabled ? (
            <Button variant="secondary" onClick={() => setAiModalOpen(true)}>
              <SparkleIcon className="size-4" />
              AI Generate Mock
            </Button>
          ) : null
        }
      />

      {paused.length > 0 && (
        <div className="space-y-3">
          {paused.map((item) => (
            <PausedItemCard key={item.id} item={item} onDone={onRefresh} />
          ))}
        </div>
      )}

      <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
        {/* Breakpoint Rules */}
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2 text-base">
              <ShieldIcon className="size-4 text-brand-accent" />
              Breakpoint Rules ({breakpoints.length})
            </CardTitle>
            <CardDescription>
              Matching live requests pause before reaching localhost until you Continue, Respond, or Abort.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-4">
            <div className="space-y-3 rounded-xl border border-border bg-background/60 p-3.5">
              <div className="grid grid-cols-[110px_1fr] gap-2">
                <SelectInput
                  label="Method"
                  value={bpMethod}
                  onChange={setBpMethod}
                  options={["ANY", "GET", "POST", "PUT", "PATCH", "DELETE"].map((m) => ({
                    value: m,
                    label: m,
                  }))}
                />
                <TextInput
                  label="Path Glob"
                  value={bpPath}
                  onChange={setBpPath}
                  placeholder="/webhooks/*"
                />
              </div>
              <div className="flex items-end gap-2">
                <div className="flex-1">
                  <TextInput
                    label="Rule Name"
                    optional
                    value={bpName}
                    onChange={setBpName}
                    placeholder="Pause Stripe webhooks"
                  />
                </div>
                <Button onClick={() => void createBreakpoint()}>
                  <PlusIcon className="size-4" />
                  Add
                </Button>
              </div>
            </div>

            <div className="divide-y divide-border rounded-xl border border-border">
              {breakpoints.length === 0 ? (
                <p className="p-4 text-xs text-muted-foreground">No breakpoint rules configured.</p>
              ) : (
                breakpoints.map((rule) => (
                  <div
                    key={rule.id}
                    className="flex items-center justify-between gap-2 px-3.5 py-2.5"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2 font-mono text-xs">
                        <Badge variant="outline">{rule.method || "ANY"}</Badge>
                        <span className="truncate font-medium">{rule.path_pattern}</span>
                      </div>
                      <p className="text-xs text-muted-foreground">{rule.name}</p>
                    </div>
                    <div className="flex items-center gap-2">
                      <Button
                        size="xs"
                        variant={rule.enabled ? "secondary" : "outline"}
                        onClick={() =>
                          void ipc
                            .upsertBreakpointRule({ ...rule, enabled: !rule.enabled })
                            .then(onRefresh)
                        }
                      >
                        {rule.enabled ? "Enabled" : "Off"}
                      </Button>
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        onClick={() => void ipc.deleteBreakpointRule(rule.id).then(onRefresh)}
                      >
                        <TrashIcon className="size-3.5 text-destructive" />
                      </Button>
                    </div>
                  </div>
                ))
              )}
            </div>
          </CardContent>
        </Card>

        {/* Local Mock Rules */}
        <Card>
          <CardHeader>
            <CardTitle className="text-base">Local Mock Rules ({mocks.length})</CardTitle>
            <CardDescription>
              Short-circuit matching requests with custom status, delay, and JSON body.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-4">
            <div className="space-y-3 rounded-xl border border-border bg-background/60 p-3.5">
              <div className="grid grid-cols-2 gap-2 sm:grid-cols-[100px_1fr_90px_90px]">
                <SelectInput
                  label="Method"
                  value={mockMethod}
                  onChange={setMockMethod}
                  options={["ANY", "GET", "POST", "PUT", "PATCH", "DELETE"].map((m) => ({
                    value: m,
                    label: m,
                  }))}
                />
                <TextInput
                  label="Path Glob"
                  value={mockPath}
                  onChange={setMockPath}
                  placeholder="/api/mock/*"
                />
                <NumberInput label="Status" value={mockStatus} onChange={setMockStatus} />
                <NumberInput label="Delay ms" value={mockDelay} onChange={setMockDelay} />
              </div>
              <CodeInput
                label="Response Body"
                value={mockBody}
                onChange={setMockBody}
                language="json"
                rows={4}
              />
              <div className="flex justify-end">
                <Button onClick={() => void createMock()}>
                  <PlusIcon className="size-4" />
                  Add Mock
                </Button>
              </div>
            </div>

            <div className="divide-y divide-border rounded-xl border border-border">
              {mocks.length === 0 ? (
                <p className="p-4 text-xs text-muted-foreground">No local mocks configured.</p>
              ) : (
                mocks.map((rule) => (
                  <div
                    key={rule.id}
                    className="flex items-center justify-between gap-2 px-3.5 py-2.5"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2 font-mono text-xs">
                        <Badge variant="outline">{rule.method || "ANY"}</Badge>
                        <span className="truncate font-medium">{rule.path_pattern}</span>
                        <Badge variant="secondary">{rule.status}</Badge>
                        {rule.delay_ms > 0 && (
                          <span className="text-[11px] text-muted-foreground">
                            +{rule.delay_ms}ms
                          </span>
                        )}
                      </div>
                      <p className="truncate font-mono text-[11px] text-muted-foreground">
                        {rule.body}
                      </p>
                    </div>
                    <div className="flex items-center gap-2">
                      <Button
                        size="xs"
                        variant={rule.enabled ? "secondary" : "outline"}
                        onClick={() =>
                          void ipc
                            .upsertMockRule({ ...rule, enabled: !rule.enabled })
                            .then(onRefresh)
                        }
                      >
                        {rule.enabled ? "Enabled" : "Off"}
                      </Button>
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        onClick={() => void ipc.deleteMockRule(rule.id).then(onRefresh)}
                      >
                        <TrashIcon className="size-3.5 text-destructive" />
                      </Button>
                    </div>
                  </div>
                ))
              )}
            </div>
          </CardContent>
        </Card>
      </div>

      <Modal
        open={aiModalOpen}
        onOpenChange={setAiModalOpen}
        title="AI Generate Mock Rule"
        description="Describe the endpoint, status code, latency, and JSON payload you want to mock."
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="outline" onClick={() => setAiModalOpen(false)}>
              Cancel
            </Button>
            <Button disabled={aiBusy} onClick={() => void runAiGenerateMock()}>
              {aiBusy ? "Generating…" : "Generate & Save"}
            </Button>
          </div>
        }
      >
        <TextInput
          label="Mock description"
          value={aiPrompt}
          onChange={setAiPrompt}
          placeholder="Return HTTP 429 rate-limit JSON for POST /api/checkout with 500ms delay"
        />
      </Modal>
    </div>
  );
}
