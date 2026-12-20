import {
  autocompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
} from "@codemirror/autocomplete";
import { linter, lintGutter, type Diagnostic } from "@codemirror/lint";
import type { Extension } from "@codemirror/state";
import { hoverTooltip, type EditorView, type Tooltip } from "@codemirror/view";
import type * as React from "react";

export type CodeSeverity = "error" | "warning" | "info";

export interface CodeDiagnostic {
  from: number;
  to: number;
  line: number;
  column: number;
  severity: CodeSeverity;
  message: string;
  hint?: string | null;
}

export type TomlKeyType = "string" | "integer" | "boolean" | "string[]" | "table" | "table[]";

export interface TomlKeySpec {
  key: string;
  type: TomlKeyType;
  description: string;
  required?: boolean;
  default_value?: string;
  example?: string;
  values?: string[];
}

export interface TomlSectionSpec {
  pattern: string;
  label: string;
  description: string;
  snippet?: string;
  allow_dynamic_keys?: boolean;
  strict_unknown_keys?: boolean;
  keys: TomlKeySpec[];
}

export interface TomlEditorSchema {
  sections: TomlSectionSpec[];
}

export interface TomlCursorContext {
  activeSection: string;
  definedKeysInBlock: Set<string>;
  inMultilineString: boolean;
  inComment: boolean;
  inArray: boolean;
}

function normalizeHeaderName(raw: string): string {
  return raw
    .trim()
    .split(".")
    .map((seg) => seg.trim().replace(/^["']|["']$/g, ""))
    .filter(Boolean)
    .join(".");
}

function matchSectionPattern(pattern: string, sectionPath: string): boolean {
  if (pattern === sectionPath) return true;
  if (!pattern || !sectionPath) return false;
  const pParts = pattern.split(".");
  const sParts = sectionPath.split(".");
  if (pParts.length !== sParts.length) return false;
  for (let i = 0; i < pParts.length; i += 1) {
    if (pParts[i] !== "*" && pParts[i] !== sParts[i]) {
      return false;
    }
  }
  return true;
}

export function findMatchingSection(
  schema: TomlEditorSchema,
  sectionPath: string,
): TomlSectionSpec | null {
  const exact = schema.sections.find((s) => s.pattern === sectionPath);
  if (exact) return exact;
  return schema.sections.find((s) => matchSectionPattern(s.pattern, sectionPath)) ?? null;
}

/**
 * Scans TOML text from offset 0 through the end of the active block, tracking multiline strings,
 * single-line strings, comments, and array nesting so `[section]` text inside strings or comments
 * never fools section detection, and already-defined key filtering stays scoped per block.
 */
export function scanTomlContext(docText: string, cursorOffset: number): TomlCursorContext {
  const clampedCursor = Math.max(0, Math.min(cursorOffset, docText.length));

  let inTripleDouble = false;
  let inTripleSingle = false;
  let inDouble = false;
  let inSingle = false;
  let inComment = false;
  let bracketDepth = 0;

  let activeSection = "";
  let blockStartLine = 0;
  let cursorLine = 0;
  let cursorInMultiline = false;
  let cursorInComment = false;
  let cursorInArray = false;

  // First pass: line-aware lexical scan up to cursorOffset
  let lineIndex = 0;
  let lineStart = 0;
  const lines = docText.split("\n");
  const lineStarts: number[] = [];
  {
    let acc = 0;
    for (const l of lines) {
      lineStarts.push(acc);
      acc += l.length + 1;
    }
  }

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i] ?? "";
    lineStart = lineStarts[i] ?? 0;
    const lineEnd = lineStart + line.length;
    const isCursorLine = clampedCursor >= lineStart && clampedCursor <= lineEnd;

    const lineStartsOutsideMultiline = !inTripleDouble && !inTripleSingle && bracketDepth === 0;
    if (lineStartsOutsideMultiline && lineStart <= clampedCursor) {
      const trimmed = line.trim();
      if (!trimmed.startsWith("#") && trimmed.startsWith("[")) {
        const headerMatch = trimmed.match(/^\[\[?\s*([^\]#]+?)\s*\]\]?(?:\s*#.*)?$/);
        if (headerMatch?.[1] && !isCursorLine) {
          activeSection = normalizeHeaderName(headerMatch[1]);
          blockStartLine = i;
        }
      }
    }

    // Walk characters in this line
    inDouble = false;
    inSingle = false;
    inComment = false;

    const limit = isCursorLine ? clampedCursor - lineStart : line.length;
    for (let j = 0; j < limit; j += 1) {
      const ch = line[j];
      const next3 = line.slice(j, j + 3);

      if (inComment) continue;

      if (inTripleDouble) {
        if (ch === "\\" && j + 1 < limit) {
          j += 1;
          continue;
        }
        if (next3 === '"""') {
          inTripleDouble = false;
          j += 2;
        }
        continue;
      }

      if (inTripleSingle) {
        if (next3 === "'''") {
          inTripleSingle = false;
          j += 2;
        }
        continue;
      }

      if (inDouble) {
        if (ch === "\\" && j + 1 < limit) {
          j += 1;
          continue;
        }
        if (ch === '"') inDouble = false;
        continue;
      }

      if (inSingle) {
        if (ch === "'") inSingle = false;
        continue;
      }

      if (ch === "#") {
        inComment = true;
        continue;
      }
      if (next3 === '"""') {
        inTripleDouble = true;
        j += 2;
        continue;
      }
      if (next3 === "'''") {
        inTripleSingle = true;
        j += 2;
        continue;
      }
      if (ch === '"') {
        inDouble = true;
        continue;
      }
      if (ch === "'") {
        inSingle = true;
        continue;
      }
      if (ch === "[") {
        // Only count as value array bracket if it's not a section header at line start
        const before = line.slice(0, j).trim();
        if (before.length > 0 && !before.startsWith("[")) {
          bracketDepth += 1;
        } else if (bracketDepth > 0) {
          bracketDepth += 1;
        }
      } else if (ch === "]" && bracketDepth > 0) {
        bracketDepth -= 1;
      }
    }

    if (isCursorLine) {
      cursorLine = i;
      cursorInMultiline = inTripleDouble || inTripleSingle;
      cursorInComment = inComment;
      cursorInArray = bracketDepth > 0;
      break;
    }

    lineIndex += 1;
  }

  void lineIndex;

  // Collect keys defined in the current block (from blockStartLine until the next section header)
  const definedKeysInBlock = new Set<string>();
  let blkTripleD = false;
  let blkTripleS = false;
  let blkBracket = 0;

  for (let i = blockStartLine; i < lines.length; i += 1) {
    const line = lines[i] ?? "";
    const trimmed = line.trim();

    if (i > blockStartLine && !blkTripleD && !blkTripleS && blkBracket === 0) {
      if (!trimmed.startsWith("#") && /^\[\[?\s*[^\]#]+\s*\]\]?(?:\s*#.*)?$/.test(trimmed)) {
        break;
      }
    }

    if (i !== cursorLine && !blkTripleD && !blkTripleS && blkBracket === 0) {
      const keyMatch = line.match(/^\s*([A-Za-z0-9_-]+)\s*=/);
      if (keyMatch?.[1]) {
        definedKeysInBlock.add(keyMatch[1]);
      }
    }

    // Advance multiline string / array tracking for the rest of the block
    let d = false;
    let s = false;
    for (let j = 0; j < line.length; j += 1) {
      const ch = line[j];
      const next3 = line.slice(j, j + 3);
      if (blkTripleD) {
        if (ch === "\\" && j + 1 < line.length) {
          j += 1;
          continue;
        }
        if (next3 === '"""') {
          blkTripleD = false;
          j += 2;
        }
        continue;
      }
      if (blkTripleS) {
        if (next3 === "'''") {
          blkTripleS = false;
          j += 2;
        }
        continue;
      }
      if (d) {
        if (ch === "\\" && j + 1 < line.length) {
          j += 1;
          continue;
        }
        if (ch === '"') d = false;
        continue;
      }
      if (s) {
        if (ch === "'") s = false;
        continue;
      }
      if (ch === "#") break;
      if (next3 === '"""') {
        blkTripleD = true;
        j += 2;
      } else if (next3 === "'''") {
        blkTripleS = true;
        j += 2;
      } else if (ch === '"') {
        d = true;
      } else if (ch === "'") {
        s = true;
      } else if (ch === "[") {
        const before = line.slice(0, j).trim();
        if (before.length > 0 && !before.startsWith("[")) blkBracket += 1;
        else if (blkBracket > 0) blkBracket += 1;
      } else if (ch === "]" && blkBracket > 0) {
        blkBracket -= 1;
      }
    }
  }

  return {
    activeSection,
    definedKeysInBlock,
    inMultilineString: cursorInMultiline,
    inComment: cursorInComment,
    inArray: cursorInArray,
  };
}

function buildKeyInsert(spec: TomlKeySpec): string {
  switch (spec.type) {
    case "string":
      return `${spec.key} = ""`;
    case "string[]":
      return `${spec.key} = []`;
    case "boolean":
      return `${spec.key} = ${spec.default_value === "true" ? "true" : "false"}`;
    case "integer":
      return `${spec.key} = `;
    case "table":
    case "table[]":
      return `${spec.key} = `;
  }
}

export function createTomlAutocompleteExtension(schema: TomlEditorSchema): Extension {
  const source = (context: CompletionContext): CompletionResult | null => {
    const docText = context.state.doc.toString();
    const line = context.state.doc.lineAt(context.pos);
    const beforeCursor = line.text.slice(0, context.pos - line.from);
    const ctx = scanTomlContext(docText, context.pos);

    if (ctx.inMultilineString || ctx.inComment) {
      return null;
    }

    // 1. Section header completion when line starts with `[`
    const headerPrefix = beforeCursor.match(/^\s*(\[\[?[^\]]*)$/);
    if (headerPrefix) {
      const from = line.from + beforeCursor.indexOf("[");
      const options: Completion[] = schema.sections
        .filter((s) => s.pattern !== "")
        .map((s) => ({
          label: s.label,
          type: "namespace",
          detail: "section",
          info: s.description,
          apply: s.snippet ?? s.label,
        }));
      if (options.length === 0) return null;
      return { from, options, validFor: /^\[[\w.*-]*$/ };
    }

    const section = findMatchingSection(schema, ctx.activeSection);
    if (!section || section.allow_dynamic_keys) {
      return null;
    }

    // 2. Value completion after `key = ...`
    const valueMatch = beforeCursor.match(/^\s*([A-Za-z0-9_-]+)\s*=\s*(.*)$/);
    if (valueMatch?.[1]) {
      const keyName = valueMatch[1];
      const rawValPrefix = valueMatch[2] ?? "";
      const spec = section.keys.find((k) => k.key === keyName);
      if (!spec) return null;

      if (spec.values && spec.values.length > 0) {
        const quoted = rawValPrefix.startsWith('"');
        const inner = quoted ? rawValPrefix.slice(1) : rawValPrefix;
        const from = context.pos - rawValPrefix.length;
        return {
          from,
          options: spec.values
            .filter((v) => v.toLowerCase().startsWith(inner.toLowerCase()))
            .map((v) => ({
              label: `"${v}"`,
              type: "enum",
              detail: spec.key,
              info: spec.description,
              apply: `"${v}"`,
            })),
        };
      }

      if (spec.type === "boolean") {
        const from = context.pos - rawValPrefix.length;
        return {
          from,
          options: ["true", "false"].map((v) => ({
            label: v,
            type: "keyword",
            detail: "boolean",
            info: spec.description,
          })),
          validFor: /^[a-z]*$/,
        };
      }

      return null;
    }

    // 3. Key completion at start of line (only when not inside a multiline array)
    if (ctx.inArray) {
      return null;
    }

    const keyMatch = beforeCursor.match(/^\s*([A-Za-z0-9_-]*)$/);
    if (!keyMatch) {
      return null;
    }

    const typed = keyMatch[1] ?? "";
    if (!typed && !context.explicit) {
      return null;
    }

    const from = context.pos - typed.length;
    const options: Completion[] = section.keys
      .filter((k) => !ctx.definedKeysInBlock.has(k.key))
      .filter((k) => k.type !== "table" && k.type !== "table[]")
      .map((k) => ({
        label: k.key,
        type: "property",
        detail: k.required ? `${k.type} · required` : k.type,
        info: k.example ? `${k.description}\nExample: ${k.example}` : k.description,
        apply: buildKeyInsert(k),
      }));

    if (options.length === 0) return null;
    return { from, options, validFor: /^[A-Za-z0-9_-]*$/ };
  };

  return autocompletion({
    override: [source],
    activateOnTyping: true,
    icons: false,
  });
}

export function createTomlHoverExtension(schema: TomlEditorSchema): Extension {
  return hoverTooltip((view: EditorView, pos: number): Tooltip | null => {
    const docText = view.state.doc.toString();
    const line = view.state.doc.lineAt(pos);
    const ctx = scanTomlContext(docText, pos);

    if (ctx.inMultilineString || ctx.inComment) {
      return null;
    }

    // Check section header hover
    const trimmed = line.text.trim();
    const headerMatch = trimmed.match(/^\[\[?\s*([^\]#]+?)\s*\]\]?(?:\s*#.*)?$/);
    if (headerMatch?.[1]) {
      const normalized = normalizeHeaderName(headerMatch[1]);
      const sec = findMatchingSection(schema, normalized);
      if (!sec) return null;
      return {
        pos: line.from,
        end: line.to,
        above: true,
        create() {
          const dom = document.createElement("div");
          dom.className = "cm-toml-hover";
          const title = document.createElement("div");
          title.className = "cm-toml-hover-title";
          title.textContent = sec.label;
          const desc = document.createElement("div");
          desc.className = "cm-toml-hover-desc";
          desc.textContent = sec.description;
          dom.append(title, desc);
          return { dom };
        },
      };
    }

    // Check key hover (`key = ...`)
    const keyMatch = line.text.match(/^(\s*)([A-Za-z0-9_-]+)\s*=/);
    if (!keyMatch?.[2]) return null;
    const keyStart = line.from + (keyMatch[1]?.length ?? 0);
    const keyEnd = keyStart + keyMatch[2].length;
    if (pos < keyStart || pos > keyEnd) return null;

    const section = findMatchingSection(schema, ctx.activeSection);
    if (!section) return null;
    const spec = section.keys.find((k) => k.key === keyMatch[2]);
    if (!spec) return null;

    return {
      pos: keyStart,
      end: keyEnd,
      above: true,
      create() {
        const dom = document.createElement("div");
        dom.className = "cm-toml-hover";

        const header = document.createElement("div");
        header.className = "cm-toml-hover-title";
        header.textContent = `${spec.key}: ${spec.type}`;
        if (spec.required) {
          const badge = document.createElement("span");
          badge.className = "cm-toml-hover-badge";
          badge.textContent = "required";
          header.append(" ", badge);
        } else if (spec.default_value) {
          const badge = document.createElement("span");
          badge.className = "cm-toml-hover-badge";
          badge.textContent = `default ${spec.default_value}`;
          header.append(" ", badge);
        }

        const desc = document.createElement("div");
        desc.className = "cm-toml-hover-desc";
        desc.textContent = spec.description;

        dom.append(header, desc);

        if (spec.example) {
          const ex = document.createElement("div");
          ex.className = "cm-toml-hover-example";
          ex.textContent = `Example: ${spec.key} = ${spec.example}`;
          dom.append(ex);
        }

        return { dom };
      },
    };
  });
}

export function createLintExtension(
  onLintRef: React.RefObject<
    ((value: string) => Promise<CodeDiagnostic[]> | CodeDiagnostic[]) | undefined
  >,
  onDiagnosticsChangeRef: React.RefObject<((diagnostics: CodeDiagnostic[]) => void) | undefined>,
  lintDelayMs: number,
): Extension[] {
  let generation = 0;
  let lastApplied: Diagnostic[] = [];

  const lintSource = linter(
    async (view: EditorView): Promise<Diagnostic[]> => {
      const lintFn = onLintRef.current;
      if (!lintFn) return [];

      const gen = ++generation;
      const docText = view.state.doc.toString();

      let rawDiagnostics: CodeDiagnostic[];
      try {
        rawDiagnostics = await lintFn(docText);
      } catch {
        return lastApplied;
      }

      // Discard stale async results if a newer edit/lint started while awaiting IPC
      if (gen !== generation || view.state.doc.toString() !== docText) {
        return lastApplied;
      }

      onDiagnosticsChangeRef.current?.(rawDiagnostics);

      const docLen = view.state.doc.length;
      const mapped: Diagnostic[] = rawDiagnostics.map((d) => {
        const from = Math.max(0, Math.min(d.from, docLen));
        const to = Math.max(from, Math.min(d.to, docLen));
        return {
          from,
          to,
          severity: d.severity,
          message: d.hint ? `${d.message}\n${d.hint}` : d.message,
        };
      });
      lastApplied = mapped;
      return mapped;
    },
    { delay: lintDelayMs },
  );

  return [lintGutter(), lintSource];
}
