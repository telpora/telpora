import * as React from "react";
import { XIcon } from "@phosphor-icons/react";
import { cn } from "../lib/cn";
import { Field } from "./field";
import { useFieldError, useFormContext } from "./form-context";

export interface TagInputProps {
  id?: string;
  name?: string;
  label?: React.ReactNode;
  hint?: React.ReactNode;
  error?: string;
  required?: boolean;
  optional?: boolean;
  disabled?: boolean;
  placeholder?: string;
  value: string[];
  onChange: (value: string[]) => void;
  validate?: (tag: string) => string | null;
  mono?: boolean;
  wrapperClassName?: string;
}

export function TagInput({
  id,
  name,
  label,
  hint,
  error,
  required,
  optional,
  disabled,
  placeholder = "Type and press Enter",
  value,
  onChange,
  validate,
  mono = false,
  wrapperClassName,
}: TagInputProps) {
  const autoId = React.useId();
  const fieldId = id ?? autoId;
  const [draft, setDraft] = React.useState("");
  const [localError, setLocalError] = React.useState<string | undefined>();
  const resolvedError = useFieldError(name, error ?? localError);
  const { processing } = useFormContext();
  const isDisabled = Boolean(disabled || processing);

  const commit = (raw: string) => {
    const trimmed = raw.trim();
    if (!trimmed) return;
    if (validate) {
      const msg = validate(trimmed);
      if (msg) {
        setLocalError(msg);
        return;
      }
    }
    setLocalError(undefined);
    if (!value.includes(trimmed)) {
      onChange([...value, trimmed]);
    }
    setDraft("");
  };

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
      <div
        className={cn(
          "flex min-h-9 flex-wrap items-center gap-1.5 rounded-2xl border border-transparent bg-input/50 px-2.5 py-1.5 text-sm transition-[color,box-shadow,background-color] focus-within:border-ring focus-within:ring-3 focus-within:ring-ring/30",
          resolvedError && "border-destructive ring-3 ring-destructive/20",
          isDisabled && "opacity-50",
        )}
      >
        {value.map((tag) => (
          <span
            key={tag}
            className={cn(
              "inline-flex items-center gap-1 rounded-full bg-secondary px-2.5 py-0.5 text-xs font-medium text-secondary-foreground",
              mono && "font-mono",
            )}
          >
            <span>{tag}</span>
            {!isDisabled ? (
              <button
                type="button"
                onClick={() => onChange(value.filter((t) => t !== tag))}
                aria-label={`Remove ${tag}`}
                className="text-muted-foreground hover:text-foreground"
              >
                <XIcon size={12} />
              </button>
            ) : null}
          </span>
        ))}
        <input
          id={fieldId}
          name={name}
          type="text"
          disabled={isDisabled}
          value={draft}
          placeholder={value.length === 0 ? placeholder : ""}
          onChange={(e) => {
            setDraft(e.target.value);
            if (localError) setLocalError(undefined);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === ",") {
              e.preventDefault();
              commit(draft);
            } else if (e.key === "Backspace" && draft === "" && value.length > 0) {
              onChange(value.slice(0, -1));
            }
          }}
          onBlur={() => {
            if (draft.trim()) commit(draft);
          }}
          className={cn(
            "min-w-28 flex-1 bg-transparent py-0.5 text-sm outline-none placeholder:text-muted-foreground",
            mono && "font-mono",
          )}
        />
      </div>
    </Field>
  );
}
