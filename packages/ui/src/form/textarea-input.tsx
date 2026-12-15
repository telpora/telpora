import * as React from "react";
import { Textarea } from "../primitives/textarea";
import { Field } from "./field";
import { useFieldError, useFormContext } from "./form-context";

export interface TextareaInputProps
  extends Omit<React.ComponentProps<typeof Textarea>, "onChange" | "value"> {
  label?: React.ReactNode;
  hint?: React.ReactNode;
  error?: string;
  optional?: boolean;
  value: string;
  onChange: (value: string) => void;
  wrapperClassName?: string;
}

export function TextareaInput({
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
  wrapperClassName,
  ...props
}: TextareaInputProps) {
  const autoId = React.useId();
  const fieldId = id ?? autoId;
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
      <Textarea
        id={fieldId}
        name={name}
        variant={variant}
        required={required}
        disabled={disabled || processing}
        aria-invalid={Boolean(resolvedError) || undefined}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        {...props}
      />
    </Field>
  );
}
