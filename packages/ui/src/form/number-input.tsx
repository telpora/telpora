import * as React from "react";
import { Input } from "../primitives/input";
import { Field } from "./field";
import { useFieldError, useFormContext } from "./form-context";

export interface NumberInputProps
  extends Omit<React.ComponentProps<typeof Input>, "onChange" | "value" | "type"> {
  label?: React.ReactNode;
  hint?: React.ReactNode;
  error?: string;
  optional?: boolean;
  value: number | "";
  onChange: (value: number | "") => void;
  wrapperClassName?: string;
}

export function NumberInput({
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
}: NumberInputProps) {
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
      <Input
        id={fieldId}
        name={name}
        type="number"
        variant={variant}
        required={required}
        disabled={disabled || processing}
        aria-invalid={Boolean(resolvedError) || undefined}
        value={value === "" ? "" : String(value)}
        onChange={(e) => {
          const raw = e.target.value;
          if (raw === "") {
            onChange("");
            return;
          }
          const parsed = Number(raw);
          if (!Number.isNaN(parsed)) onChange(parsed);
        }}
        {...props}
      />
    </Field>
  );
}
