import * as React from "react";
import { Checkbox } from "../primitives/checkbox";
import { Label } from "../primitives/label";
import { cn } from "../lib/cn";
import { useFieldError, useFormContext } from "./form-context";

export interface CheckboxInputProps {
  id?: string;
  name?: string;
  label: React.ReactNode;
  hint?: React.ReactNode;
  error?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  className?: string;
}

export function CheckboxInput({
  id,
  name,
  label,
  hint,
  error,
  checked,
  onChange,
  disabled,
  className,
}: CheckboxInputProps) {
  const autoId = React.useId();
  const fieldId = id ?? autoId;
  const resolvedError = useFieldError(name, error);
  const { processing } = useFormContext();

  return (
    <div className={cn("flex flex-col gap-1", className)}>
      <div className="flex items-start gap-2.5">
        <Checkbox
          id={fieldId}
          name={name}
          checked={checked}
          disabled={disabled || processing}
          onCheckedChange={(next) => onChange(Boolean(next))}
          className="mt-0.5"
        />
        <div className="flex flex-col gap-0.5">
          <Label htmlFor={fieldId} className="text-sm font-medium text-foreground">
            {label}
          </Label>
          {hint ? <p className="text-xs text-muted-foreground">{hint}</p> : null}
        </div>
      </div>
      {resolvedError ? (
        <p role="alert" className="text-xs text-destructive">
          {resolvedError}
        </p>
      ) : null}
    </div>
  );
}
