import * as React from "react";
import { CheckIcon, CopyIcon, EyeIcon, EyeSlashIcon } from "@phosphor-icons/react";
import { Input } from "../primitives/input";
import { cn } from "../lib/cn";
import { writeClipboardText } from "../lib/clipboard";
import { Field } from "./field";
import { useFieldError, useFormContext } from "./form-context";

export interface SecretInputProps
  extends Omit<React.ComponentProps<typeof Input>, "onChange" | "value" | "type"> {
  label?: React.ReactNode;
  hint?: React.ReactNode;
  error?: string;
  optional?: boolean;
  value: string;
  onChange?: (value: string) => void;
  defaultRevealed?: boolean;
  wrapperClassName?: string;
}

export function SecretInput({
  id,
  name,
  label,
  hint,
  error,
  required,
  optional,
  disabled,
  readOnly,
  value,
  onChange,
  defaultRevealed = false,
  variant = "filled",
  className,
  wrapperClassName,
  ...props
}: SecretInputProps) {
  const autoId = React.useId();
  const fieldId = id ?? autoId;
  const [revealed, setRevealed] = React.useState(defaultRevealed);
  const [copied, setCopied] = React.useState(false);
  const resolvedError = useFieldError(name, error);
  const { processing } = useFormContext();

  const handleCopy = async () => {
    if (!value) return;
    try {
      await writeClipboardText(value);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Clipboard unavailable in insecure context
    }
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
      <div className="relative">
        <Input
          id={fieldId}
          name={name}
          variant={variant}
          type={revealed ? "text" : "password"}
          required={required}
          readOnly={readOnly ?? !onChange}
          disabled={disabled || processing}
          aria-invalid={Boolean(resolvedError) || undefined}
          value={value}
          onChange={(e) => onChange?.(e.target.value)}
          className={cn("pr-20 font-mono text-xs", className)}
          {...props}
        />
        <div className="absolute inset-y-0 right-1 flex items-center gap-0.5">
          <button
            type="button"
            tabIndex={-1}
            onClick={() => setRevealed((v) => !v)}
            aria-label={revealed ? "Hide secret" : "Reveal secret"}
            className="flex size-6.5 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground"
          >
            {revealed ? <EyeSlashIcon size={14} /> : <EyeIcon size={14} />}
          </button>
          <button
            type="button"
            tabIndex={-1}
            disabled={!value}
            onClick={handleCopy}
            aria-label={copied ? "Copied" : "Copy secret"}
            className="flex size-6.5 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground disabled:opacity-40"
          >
            {copied ? (
              <CheckIcon size={14} className="text-success" />
            ) : (
              <CopyIcon size={15} />
            )}
          </button>
        </div>
      </div>
    </Field>
  );
}
