import * as React from "react";
import CodeMirror from "@uiw/react-codemirror";
import { css } from "@codemirror/lang-css";
import { html } from "@codemirror/lang-html";
import { javascript } from "@codemirror/lang-javascript";
import { json } from "@codemirror/lang-json";
import { xml } from "@codemirror/lang-xml";
import {
  HighlightStyle,
  StreamLanguage,
  syntaxHighlighting,
} from "@codemirror/language";
import { EditorView } from "@codemirror/view";
import type { Extension } from "@codemirror/state";
import { tags } from "@lezer/highlight";
import { cn } from "../lib/cn";
import { Field } from "./field";
import { useFieldError, useFormContext } from "./form-context";
import {
  createLintExtension,
  createTomlAutocompleteExtension,
  createTomlHoverExtension,
  type CodeDiagnostic,
  type TomlEditorSchema,
} from "./toml-support";

export type CodeLanguage = "json" | "javascript" | "html" | "css" | "xml" | "toml" | "text";

export function detectCodeLanguage(content: string, contentType?: string): CodeLanguage {
  const ct = (contentType ?? "").toLowerCase();
  if (ct.includes("json")) return "json";
  if (ct.includes("html")) return "html";
  if (ct.includes("javascript") || ct.includes("ecmascript")) return "javascript";
  if (ct.includes("css")) return "css";
  if (ct.includes("xml") || ct.includes("svg")) return "xml";

  const trimmed = content.trim();
  if (!trimmed) return "text";
  if (trimmed.startsWith("{") || trimmed.startsWith("[")) {
    try {
      JSON.parse(trimmed);
      return "json";
    } catch {
      // fall through
    }
  }
  if (trimmed.startsWith("<!doctype html") || trimmed.startsWith("<html")) return "html";
  if (trimmed.startsWith("<?xml") || trimmed.startsWith("<svg")) return "xml";
  return "text";
}

const tomlLanguage = StreamLanguage.define({
  token(stream) {
    if (stream.eatSpace()) return null;
    if (stream.match(/^#.*/)) return "comment";
    if (stream.match(/^\[[^\]]+\]/)) return "keyword";
    if (stream.match(/^"(?:[^"\\]|\\.)*"/) || stream.match(/^'[^']*'/)) return "string";
    if (stream.match(/^(?:true|false)\b/)) return "bool";
    if (stream.match(/^-?\d+(?:\.\d+)?\b/)) return "number";
    if (stream.match(/^[A-Za-z0-9_-]+(?=\s*=)/)) return "propertyName";
    if (stream.match(/^[=,\[\]{}.]/)) return "punctuation";
    stream.next();
    return null;
  },
});

const telporaHighlightStyle = HighlightStyle.define([
  { tag: [tags.propertyName, tags.attributeName], color: "var(--cm-key)" },
  { tag: [tags.string, tags.special(tags.string), tags.attributeValue], color: "var(--cm-string)" },
  { tag: [tags.number, tags.integer, tags.float], color: "var(--cm-number)" },
  { tag: [tags.bool, tags.null, tags.atom], color: "var(--cm-atom)" },
  { tag: [tags.keyword, tags.operatorKeyword, tags.tagName], color: "var(--cm-keyword)" },
  { tag: [tags.comment, tags.lineComment, tags.blockComment], color: "var(--cm-comment)", fontStyle: "italic" },
  { tag: [tags.punctuation, tags.bracket, tags.brace, tags.squareBracket, tags.separator], color: "var(--cm-punctuation)" },
  { tag: [tags.variableName, tags.function(tags.variableName)], color: "var(--foreground)" },
]);

const telporaEditorTheme = EditorView.theme({
  "&": {
    backgroundColor: "transparent",
    color: "var(--foreground)",
    fontSize: "12px",
    fontFamily: "var(--font-mono)",
    height: "100%",
    display: "flex",
    flexDirection: "column",
  },
  "&.cm-focused": {
    outline: "none",
  },
  ".cm-scroller": {
    fontFamily: "var(--font-mono)",
    lineHeight: "1.6",
    flex: "1 1 auto",
    alignItems: "stretch !important",
  },
  ".cm-content": {
    caretColor: "var(--brand-accent)",
    padding: "10px 0",
    minHeight: "100%",
  },
  ".cm-line": {
    padding: "0 12px",
  },
  ".cm-gutters": {
    backgroundColor: "color-mix(in srgb, var(--muted) 45%, transparent)",
    color: "var(--muted-foreground)",
    borderRight: "1px solid var(--border)",
    fontSize: "11px",
    fontVariantNumeric: "tabular-nums",
    alignSelf: "stretch",
    minHeight: "100% !important",
  },
  ".cm-lineNumbers .cm-gutterElement": {
    padding: "0 10px 0 12px",
    minWidth: "36px",
  },
  ".cm-foldGutter .cm-gutterElement": {
    padding: "0 4px",
  },
  ".cm-activeLine": {
    backgroundColor: "color-mix(in srgb, var(--foreground) 4%, transparent)",
  },
  ".cm-activeLineGutter": {
    backgroundColor: "color-mix(in srgb, var(--foreground) 5%, transparent)",
    color: "var(--foreground)",
  },
  ".cm-cursor, .cm-dropCursor": {
    borderLeftColor: "var(--brand-accent)",
    borderLeftWidth: "2px",
  },
  "&.cm-focused .cm-selectionBackground, .cm-selectionBackground": {
    backgroundColor: "color-mix(in srgb, var(--brand-accent) 26%, transparent) !important",
  },
  ".cm-content ::selection, .cm-line ::selection": {
    backgroundColor: "color-mix(in srgb, var(--brand-accent) 26%, transparent)",
    color: "var(--foreground)",
  },
  ".cm-matchingBracket, .cm-nonmatchingBracket": {
    backgroundColor: "color-mix(in srgb, var(--brand-accent) 20%, transparent)",
    outline: "1px solid color-mix(in srgb, var(--brand-accent) 45%, transparent)",
    borderRadius: "3px",
  },
  ".cm-placeholder": {
    color: "var(--muted-foreground)",
  },
  ".cm-tooltip": {
    backgroundColor: "var(--popover)",
    color: "var(--popover-foreground)",
    border: "1px solid var(--border)",
    borderRadius: "10px",
    boxShadow: "0 8px 24px -6px rgb(0 0 0 / 0.25)",
    overflow: "hidden",
  },
  ".cm-tooltip-autocomplete > ul": {
    fontFamily: "var(--font-mono)",
    fontSize: "11.5px",
    maxHeight: "220px",
  },
  ".cm-tooltip-autocomplete > ul > li": {
    padding: "4px 10px",
  },
  ".cm-tooltip-autocomplete > ul > li[aria-selected]": {
    backgroundColor: "color-mix(in srgb, var(--brand-accent) 18%, transparent)",
    color: "var(--foreground)",
  },
  ".cm-completionDetail": {
    color: "var(--muted-foreground)",
    marginLeft: "8px",
    fontSize: "10.5px",
  },
  ".cm-completionInfo": {
    padding: "8px 10px",
    fontSize: "11.5px",
    lineHeight: "1.45",
    color: "var(--muted-foreground)",
    borderLeft: "1px solid var(--border)",
    maxWidth: "280px",
    whiteSpace: "pre-wrap",
  },
  ".cm-toml-hover": {
    padding: "8px 10px",
    maxWidth: "320px",
    fontSize: "11.5px",
    lineHeight: "1.45",
  },
  ".cm-toml-hover-title": {
    fontFamily: "var(--font-mono)",
    fontWeight: "600",
    color: "var(--foreground)",
    marginBottom: "3px",
  },
  ".cm-toml-hover-badge": {
    fontSize: "10px",
    fontWeight: "500",
    padding: "1px 5px",
    borderRadius: "4px",
    backgroundColor: "var(--muted)",
    color: "var(--muted-foreground)",
  },
  ".cm-toml-hover-desc": {
    color: "var(--muted-foreground)",
  },
  ".cm-toml-hover-example": {
    marginTop: "4px",
    fontFamily: "var(--font-mono)",
    fontSize: "10.5px",
    color: "var(--foreground)",
    opacity: "0.85",
  },
  ".cm-lintRange-error": {
    backgroundImage: "none",
    textDecoration: "underline wavy var(--destructive)",
    textUnderlineOffset: "3px",
  },
  ".cm-lintRange-warning": {
    backgroundImage: "none",
    textDecoration: "underline wavy var(--warning)",
    textUnderlineOffset: "3px",
  },
  ".cm-lintRange-info": {
    backgroundImage: "none",
    textDecoration: "underline dotted var(--muted-foreground)",
    textUnderlineOffset: "3px",
  },
  ".cm-diagnostic": {
    padding: "6px 10px",
    fontSize: "11.5px",
    lineHeight: "1.45",
    whiteSpace: "pre-wrap",
  },
  ".cm-diagnostic-error": {
    borderLeft: "3px solid var(--destructive)",
  },
  ".cm-diagnostic-warning": {
    borderLeft: "3px solid var(--warning)",
  },
  ".cm-diagnostic-info": {
    borderLeft: "3px solid var(--muted-foreground)",
  },
  ".cm-gutter-lint": {
    width: "14px",
  },
});

function languageExtensions(lang?: string): Extension[] {
  switch ((lang ?? "").toLowerCase()) {
    case "json":
      return [json()];
    case "js":
    case "javascript":
    case "ts":
    case "typescript":
      return [javascript({ typescript: true })];
    case "html":
      return [html()];
    case "css":
      return [css()];
    case "xml":
    case "svg":
      return [xml()];
    case "toml":
      return [tomlLanguage];
    default:
      return [];
  }
}

export interface CodeInputProps {
  id?: string;
  name?: string;
  label?: React.ReactNode;
  hint?: React.ReactNode;
  error?: string;
  required?: boolean;
  optional?: boolean;
  disabled?: boolean;
  readOnly?: boolean;
  value: string;
  onChange?: (value: string) => void;
  language?: string;
  rows?: number;
  minHeight?: string;
  maxHeight?: string;
  placeholder?: string;
  /** Optional async/sync validator returning structured diagnostics for inline squiggles & gutter markers. */
  onLint?: (value: string) => Promise<CodeDiagnostic[]> | CodeDiagnostic[];
  /** Debounce delay in ms before running `onLint` after edits (default 250ms). */
  lintDelayMs?: number;
  /** Optional callback receiving the latest generation-guarded diagnostics from `onLint`. */
  onDiagnosticsChange?: (diagnostics: CodeDiagnostic[]) => void;
  /** Optional declarative TOML schema enabling context-aware autocomplete and hover documentation. */
  tomlSchema?: TomlEditorSchema;
  wrapperClassName?: string;
  className?: string;
}

/**
 * Syntax-highlighted CodeMirror 6 editor/viewer wrapped cleanly as a Layer 2 `@telpora/ui` input.
 */
export function CodeInput({
  id,
  name,
  label,
  hint,
  error,
  required,
  optional,
  disabled,
  readOnly = false,
  value,
  onChange,
  language,
  rows = 10,
  minHeight,
  maxHeight = "440px",
  placeholder,
  onLint,
  lintDelayMs = 250,
  onDiagnosticsChange,
  tomlSchema,
  wrapperClassName,
  className,
}: CodeInputProps) {
  const autoId = React.useId();
  const fieldId = id ?? autoId;
  const resolvedError = useFieldError(name, error);
  const { processing } = useFormContext();
  const isReadOnly = readOnly || disabled || processing;

  const onLintRef = React.useRef(onLint);
  onLintRef.current = onLint;
  const onDiagnosticsChangeRef = React.useRef(onDiagnosticsChange);
  onDiagnosticsChangeRef.current = onDiagnosticsChange;
  const hasLint = Boolean(onLint);

  const computedMinHeight = minHeight ?? `${Math.max(rows, 3) * 20}px`;

  const extensions = React.useMemo(() => {
    const list: Extension[] = [
      telporaEditorTheme,
      syntaxHighlighting(telporaHighlightStyle),
      EditorView.lineWrapping,
      ...languageExtensions(language),
    ];
    if (hasLint) {
      list.push(...createLintExtension(onLintRef, onDiagnosticsChangeRef, lintDelayMs));
    }
    if (tomlSchema && (language ?? "").toLowerCase() === "toml") {
      list.push(createTomlAutocompleteExtension(tomlSchema));
      list.push(createTomlHoverExtension(tomlSchema));
    }
    return list;
  }, [language, hasLint, lintDelayMs, tomlSchema]);

  const editorNode = (
    <div
      style={{ minHeight: computedMinHeight }}
      className={cn(
        "relative flex flex-col overflow-hidden rounded-xl border border-transparent bg-input transition-[border-color,box-shadow] focus-within:border-ring focus-within:ring-3 focus-within:ring-ring/30 [&>div]:flex [&>div]:flex-1 [&>div]:flex-col [&_.cm-editor]:flex-1 [&_.cm-editor]:w-full [&_.cm-scroller]:items-stretch! [&_.cm-gutters]:self-stretch! [&_.cm-gutters]:h-auto!",
        resolvedError && "border-destructive",
        className,
      )}
    >
      {language ? (
        <span className="pointer-events-none absolute top-2 right-2.5 z-10 rounded-md bg-card/90 px-1.5 py-0.5 font-mono text-[10px] font-medium uppercase text-muted-foreground backdrop-blur-xs">
          {language}
        </span>
      ) : null}
      <CodeMirror
        id={fieldId}
        theme="none"
        value={value}
        onChange={(next) => onChange?.(next)}
        editable={!isReadOnly}
        readOnly={isReadOnly}
        placeholder={placeholder}
        extensions={extensions}
        minHeight={computedMinHeight}
        maxHeight={maxHeight}
        basicSetup={{
          lineNumbers: true,
          foldGutter: true,
          highlightActiveLine: !isReadOnly,
          highlightActiveLineGutter: !isReadOnly,
          bracketMatching: true,
          autocompletion: false,
        }}
      />
    </div>
  );

  if (!label && !hint && !resolvedError) {
    return <div className={wrapperClassName}>{editorNode}</div>;
  }

  return (
    <Field
      id={fieldId}
      label={label}
      hint={hint}
      error={resolvedError}
      required={required}
      optional={optional}
      className={wrapperClassName}
    >
      {editorNode}
    </Field>
  );
}
