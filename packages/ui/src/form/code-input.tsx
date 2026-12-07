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
  wrapperClassName,
  className,
}: CodeInputProps) {
  const autoId = React.useId();
  const fieldId = id ?? autoId;
  const resolvedError = useFieldError(name, error);
  const { processing } = useFormContext();
  const isReadOnly = readOnly || disabled || processing;

  const computedMinHeight = minHeight ?? `${Math.max(rows, 3) * 20}px`;

  const extensions = React.useMemo(
    () => [
      telporaEditorTheme,
      syntaxHighlighting(telporaHighlightStyle),
      EditorView.lineWrapping,
      ...languageExtensions(language),
    ],
    [language],
  );

  const editorNode = (
    <div
      style={{ minHeight: computedMinHeight }}
      className={cn(
        "relative flex flex-col overflow-hidden rounded-xl border border-border/80 bg-background/70 shadow-xs transition-[border-color,box-shadow] focus-within:border-ring focus-within:ring-3 focus-within:ring-ring/30 dark:border-white/12 dark:bg-background/50 [&>div]:flex [&>div]:flex-1 [&>div]:flex-col [&_.cm-editor]:flex-1 [&_.cm-editor]:w-full [&_.cm-scroller]:items-stretch! [&_.cm-gutters]:self-stretch! [&_.cm-gutters]:h-auto!",
        resolvedError && "border-destructive",
        className,
      )}
    >
      {language ? (
        <span className="pointer-events-none absolute top-2 right-2.5 z-10 rounded-md border border-border/60 bg-card/90 px-1.5 py-0.5 font-mono text-[10px] font-medium uppercase text-muted-foreground backdrop-blur-xs">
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
