import * as React from "react";
import { EyeIcon, EyeSlashIcon } from "@phosphor-icons/react";
import { Input } from "../primitives/input";
import { cn } from "../lib/cn";
import { Field } from "./field";
import { useFieldError, useFormContext } from "./form-context";

export interface PasswordInputProps
  extends Omit<React.ComponentProps<typeof Input>, "onChange" | "value" | "type"> {
  label?: React.ReactNode;
  hint?: React.ReactNode;
  error?: string;
  optional?: boolean;
  value: string;
  onChange: (value: string) => void;
  wrapperClassName?: string;
}

export function PasswordInput({
  id,
  name,
  label,
  hint,
  error,
  required,
  optional,
  disabled,
  value,
  onChange,
  variant = "filled",
  className,
  wrapperClassName,
  ...props
}: PasswordInputProps) {
  const autoId = React.useId();
  const fieldId = id ?? autoId;
  const [visible, setVisible] = React.useState(false);
  const resolvedError = useFieldError(name, error);
  const { processing } = useFormContext();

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
          type={visible ? "text" : "password"}
          required={required}
          disabled={disabled || processing}
          aria-invalid={Boolean(resolvedError) || undefined}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          className={cn("pr-10", className)}
          {...props}
        />
        <button
          type="button"
          tabIndex={-1}
          disabled={disabled || processing}
          onClick={() => setVisible((v) => !v)}
          aria-label={visible ? "Hide password" : "Show password"}
          className="absolute inset-y-0 right-0 flex items-center px-3 text-muted-foreground transition-colors hover:text-foreground disabled:opacity-50"
        >
          {visible ? <EyeSlashIcon size={16} /> : <EyeIcon size={16} />}
        </button>
      </div>
    </Field>
  );
}
