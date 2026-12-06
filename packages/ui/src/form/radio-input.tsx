import * as React from "react";
import { RadioGroup, RadioGroupItem } from "../primitives/radio-group";
import { Label } from "../primitives/label";
import { cn } from "../lib/cn";
import { Field } from "./field";
import { useFieldError, useFormContext } from "./form-context";

export interface RadioOption {
  value: string;
  label: string;
  hint?: string;
  disabled?: boolean;
}

export interface RadioInputProps {
  id?: string;
  name?: string;
  label?: React.ReactNode;
  hint?: React.ReactNode;
  error?: string;
  required?: boolean;
  optional?: boolean;
  disabled?: boolean;
  value: string;
  onChange: (value: string) => void;
  options: RadioOption[];
  orientation?: "vertical" | "horizontal";
  wrapperClassName?: string;
}

export function RadioInput({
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
  options,
  orientation = "vertical",
  wrapperClassName,
}: RadioInputProps) {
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
      <RadioGroup
        id={fieldId}
        name={name}
        value={value}
        disabled={disabled || processing}
        onValueChange={(next) => {
          if (typeof next === "string") onChange(next);
        }}
        className={cn(
          orientation === "horizontal" ? "flex flex-wrap gap-4" : "flex flex-col gap-2.5",
        )}
      >
        {options.map((opt) => {
          const itemId = `${fieldId}-${opt.value}`;
          return (
            <div key={opt.value} className="flex items-start gap-2.5">
              <RadioGroupItem
                id={itemId}
                value={opt.value}
                disabled={opt.disabled || disabled || processing}
                className="mt-0.5"
              />
              <div className="flex flex-col gap-0.5">
                <Label htmlFor={itemId} className="text-sm font-medium text-foreground">
                  {opt.label}
                </Label>
                {opt.hint ? (
                  <p className="text-xs text-muted-foreground">{opt.hint}</p>
                ) : null}
              </div>
            </div>
          );
        })}
      </RadioGroup>
    </Field>
  );
}
