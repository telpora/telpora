import { useCallback, useEffect, useMemo, useState } from "react";
import {
  CodeIcon,
  FlaskIcon,
  PlusIcon,
  PuzzlePieceIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import {
  DECODER_TOML_SCHEMA,
  type DecoderSummary,
} from "@telpora/shared";
import {
  Badge,
  Button,
  CodeInput,
  Disclosure,
  EmptyState,
  FilterGroup,
  ResourceList,
  ResourceRow,
  SearchInput,
  SectionCard,
  Sheet,
  TextInput,
  toast,
} from "@telpora/ui";
import { ipc } from "../../lib/ipc";
import { BrandLogo } from "../brand-logo";

const STARTER_DECODER_TOML = `name = "my-webhook"
display_name = "My Webhook"
category = "webhook"
header_match = "x-webhook-event"
event_json_path = "type"
delivery_id_json_path = "id"
summary_json_paths = ["data.id", "data.status"]
`;

export interface DecodersSettingsProps {
  decoders: DecoderSummary[];
  initialDecoderToml?: string | null;
  onClearInitialDecoder?: () => void;
  onDecodersChanged: (next: DecoderSummary[]) => void;
  onReload: () => Promise<void>;
}

export function DecodersSettings({
  decoders,
  initialDecoderToml,
  onClearInitialDecoder,
  onDecodersChanged,
  onReload,
}: DecodersSettingsProps) {
  const [search, setSearch] = useState("");
  const [category, setCategory] = useState("all");

  // Drawer editor state
  const [editorOpen, setEditorOpen] = useState(false);
  const [decoderName, setDecoderName] = useState("");
  const [decoderToml, setDecoderToml] = useState(initialDecoderToml ?? "");
  const [saving, setSaving] = useState(false);

  const lintDecoderToml = useCallback((raw: string) => ipc.validateToml("decoder", raw), []);

  // Sandbox test state
  const [testPath, setTestPath] = useState("/webhooks/stripe");
  const [testHeader, setTestHeader] = useState("stripe-signature: t=123,v1=abc");
  const [testBody, setTestBody] = useState('{"type": "invoice.paid", "id": "evt_123"}');
  const [testing, setTesting] = useState(false);
  const [testOutput, setTestOutput] = useState<string | null>(null);

  useEffect(() => {
    if (initialDecoderToml) {
      setDecoderToml(initialDecoderToml);
      setEditorOpen(true);
    }
  }, [initialDecoderToml]);

  const customDecoders = useMemo(() => decoders.filter((d) => !d.builtin), [decoders]);
  const builtinDecoders = useMemo(() => decoders.filter((d) => d.builtin), [decoders]);

  const categories = useMemo(() => {
    const counts = new Map<string, number>();
    for (const d of builtinDecoders) {
      const cat = d.category || "other";
      counts.set(cat, (counts.get(cat) ?? 0) + 1);
    }
    return [
      { id: "all", label: "All", count: builtinDecoders.length },
      ...Array.from(counts.entries())
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([cat, count]) => ({
          id: cat,
          label: cat.charAt(0).toUpperCase() + cat.slice(1),
          count,
        })),
    ];
  }, [builtinDecoders]);

  const filteredBuiltins = useMemo(() => {
    const q = search.trim().toLowerCase();
    return builtinDecoders.filter((d) => {
      if (category !== "all" && (d.category || "other") !== category) return false;
      if (!q) return true;
      return (
        (d.display_name || "").toLowerCase().includes(q) ||
        d.name.toLowerCase().includes(q) ||
        (d.category || "").toLowerCase().includes(q)
      );
    });
  }, [builtinDecoders, category, search]);

  const openNewDecoder = () => {
    setDecoderName("");
    setDecoderToml(STARTER_DECODER_TOML);
    setTestOutput(null);
    setEditorOpen(true);
  };

  const handleSave = async () => {
    if (!decoderName.trim() || !decoderToml.trim()) {
      toast.error("Enter a decoder name and TOML definition.");
      return;
    }
    const freshDiags = await ipc.validateToml("decoder", decoderToml);
    const firstErr = freshDiags.find((d) => d.severity === "error");
    if (firstErr) {
      toast.error(
        `Line ${firstErr.line}:${firstErr.column} — ${firstErr.message}${firstErr.hint ? ` (${firstErr.hint})` : ""}`,
      );
      return;
    }
    setSaving(true);
    try {
      const next = await ipc.saveCustomDecoder({
        name: decoderName.trim(),
        raw_toml: decoderToml,
      });
      onDecodersChanged(next);
      setDecoderName("");
      setDecoderToml("");
      setTestOutput(null);
      setEditorOpen(false);
      onClearInitialDecoder?.();
      toast.success("Custom decoder saved");
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleTest = async () => {
    if (!decoderToml.trim()) {
      toast.error("Enter a TOML decoder definition first.");
      return;
    }
    const freshDiags = await ipc.validateToml("decoder", decoderToml);
    const firstErr = freshDiags.find((d) => d.severity === "error");
    if (firstErr) {
      toast.error(
        `Line ${firstErr.line}:${firstErr.column} — ${firstErr.message}${firstErr.hint ? ` (${firstErr.hint})` : ""}`,
      );
      return;
    }
    setTesting(true);
    setTestOutput(null);
    try {
      const headers: Array<[string, string]> = testHeader
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean)
        .map((line) => {
          const idx = line.indexOf(":");
          if (idx === -1) return [line, ""] as [string, string];
          return [line.slice(0, idx).trim(), line.slice(idx + 1).trim()] as [string, string];
        });
      const res = await ipc.testCustomDecoder({
        raw_toml: decoderToml,
        path: testPath.trim() || "/",
        headers,
        body: testBody,
      });
      setTestOutput(JSON.stringify(res, null, 2));
    } catch (err) {
      setTestOutput(`Error: ${err instanceof Error ? err.message : String(err)}`);
    } finally {
      setTesting(false);
    }
  };

  return (
    <div className="space-y-5">
      {/* Custom Decoders Card */}
      <SectionCard
        flush={customDecoders.length > 0}
        icon={<CodeIcon weight="duotone" />}
        title="Custom Decoders"
        description="Parse proprietary webhooks and automatically label events in Traffic Inspector."
        badge={
          customDecoders.length > 0 ? (
            <Badge variant="secondary" className="font-mono text-[11px] tabular-nums">
              {customDecoders.length}
            </Badge>
          ) : undefined
        }
        actions={
          <Button size="xs" onClick={openNewDecoder}>
            <PlusIcon size={13} />
            New Decoder
          </Button>
        }
      >
        {customDecoders.length === 0 ? (
          <EmptyState
            compact
            title="No custom decoders yet"
            description="Create a TOML decoder to extract event names and metadata from your own webhooks."
            action={
              <Button size="sm" variant="outline" onClick={openNewDecoder}>
                <PlusIcon size={14} />
                Create Decoder
              </Button>
            }
          />
        ) : (
          <ResourceList contained={false}>
            {customDecoders.map((dec) => (
              <ResourceRow
                key={dec.name}
                title={dec.display_name || dec.name}
                subtitle={<span className="capitalize">{dec.category}</span>}
                actions={
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    title="Delete custom decoder"
                    className="text-text-muted hover:bg-destructive-soft hover:text-destructive"
                    onClick={async () => {
                      await ipc.deleteCustomDecoder(dec.name);
                      await onReload();
                      toast.success("Decoder removed");
                    }}
                  >
                    <TrashIcon size={14} />
                  </Button>
                }
              />
            ))}
          </ResourceList>
        )}
      </SectionCard>

      {/* Built-in Decoders Grid */}
      <SectionCard
        icon={<PuzzlePieceIcon weight="duotone" />}
        title="Built-in Decoders"
        description="Automatic provider detection and event parsing included out of the box."
        badge={
          <Badge variant="secondary" className="font-mono text-[11px] tabular-nums">
            {builtinDecoders.length}
          </Badge>
        }
      >
        <div className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            {categories.length > 2 ? (
              <FilterGroup
                ariaLabel="Filter decoders by category"
                value={category}
                onValueChange={setCategory}
                items={categories}
              />
            ) : (
              <div />
            )}
            <SearchInput
              value={search}
              onChange={setSearch}
              placeholder="Search providers…"
              wrapperClassName="w-full sm:w-56"
            />
          </div>

          {filteredBuiltins.length === 0 ? (
            <p className="rounded-xl bg-card-nested px-4 py-6 text-center text-xs text-text-secondary">
              No built-in decoders match your search.
            </p>
          ) : (
            <div className="grid gap-2.5 sm:grid-cols-2 lg:grid-cols-3">
              {filteredBuiltins.map((dec) => (
                <div
                  key={dec.name}
                  className="flex items-center justify-between gap-2.5 rounded-xl bg-card-nested px-3 py-2.5"
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    <span className="flex size-7 shrink-0 items-center justify-center rounded-lg bg-surface-recessed">
                      <BrandLogo
                        name={dec.name}
                        className="size-4"
                        fallback={dec.category === "ai" ? "robot" : "code"}
                      />
                    </span>
                    <span className="truncate text-[13px] font-medium text-text-heading">
                      {dec.display_name || dec.name}
                    </span>
                  </div>
                  <Badge variant="outline" className="shrink-0 text-[10.5px] capitalize">
                    {dec.category}
                  </Badge>
                </div>
              ))}
            </div>
          )}
        </div>
      </SectionCard>

      {/* Custom Decoder Sheet */}
      <Sheet
        open={editorOpen}
        onOpenChange={(open) => {
          setEditorOpen(open);
          if (!open) onClearInitialDecoder?.();
        }}
        size="lg"
        title="New Custom Decoder"
        description="Write a TOML decoder definition and test it against a sample payload before saving."
        footer={
          <div className="flex w-full justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setEditorOpen(false)}>
              Cancel
            </Button>
            <Button size="sm" disabled={saving} onClick={() => void handleSave()}>
              {saving ? "Saving…" : "Save Decoder"}
            </Button>
          </div>
        }
      >
        <div className="space-y-4">
          <TextInput
            label="Decoder Name"
            placeholder="my-webhook"
            value={decoderName}
            onChange={setDecoderName}
            autoFocus
          />
          <CodeInput
            label="TOML Definition"
            language="toml"
            value={decoderToml}
            onChange={setDecoderToml}
            tomlSchema={DECODER_TOML_SCHEMA}
            onLint={lintDecoderToml}
            minHeight="200px"
          />

          <Disclosure summary="Test against sample payload">
            <div className="space-y-3 pt-1">
              <div className="grid gap-3 sm:grid-cols-2">
                <TextInput
                  label="Sample Path"
                  value={testPath}
                  onChange={setTestPath}
                  placeholder="/webhooks/stripe"
                />
                <TextInput
                  label="Sample Header (Key: Value)"
                  value={testHeader}
                  onChange={setTestHeader}
                  placeholder="x-webhook-event: order.created"
                />
              </div>
              <CodeInput
                label="Sample Body"
                language="json"
                value={testBody}
                onChange={setTestBody}
                minHeight="90px"
              />
              <div className="flex items-center justify-end">
                <Button
                  size="xs"
                  variant="outline"
                  disabled={testing}
                  onClick={() => void handleTest()}
                >
                  <FlaskIcon size={13} />
                  {testing ? "Running…" : "Run Test"}
                </Button>
              </div>
              {testOutput ? (
                <pre className="selectable max-h-48 overflow-auto rounded-xl bg-surface-recessed p-3 font-mono text-xs text-text-heading">
                  {testOutput}
                </pre>
              ) : null}
            </div>
          </Disclosure>
        </div>
      </Sheet>
    </div>
  );
}
