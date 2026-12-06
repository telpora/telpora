import * as React from "react";
import { Switch } from "../primitives/switch";
import { Label } from "../primitives/label";
import { cn } from "../lib/cn";
import { useFieldError, useFormContext } from "./form-context";

export interface SwitchInputProps {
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

export function SwitchInput({
  id,
  name,
  label,
  hint,
  error,
  checked,
  onChange,
  disabled,
  className,
}: SwitchInputProps) {
  const autoId = React.useId();
  const fieldId = id ?? autoId;
  const resolvedError = useFieldError(name, error);
  const { processing } = useFormContext();

  return (
    <div className={cn("flex flex-col gap-1", className)}>
      <div className="flex items-center justify-between gap-4">
        <div className="flex flex-col gap-0.5">
          <Label htmlFor={fieldId} className="text-sm font-medium text-foreground">
            {label}
          </Label>
          {hint ? <p className="text-xs text-muted-foreground">{hint}</p> : null}
        </div>
        <Switch
          id={fieldId}
          name={name}
          checked={checked}
          disabled={disabled || processing}
          onCheckedChange={(next) => onChange(Boolean(next))}
        />
      </div>
      {resolvedError ? (
        <p role="alert" className="text-xs text-destructive">
          {resolvedError}
        </p>
      ) : null}
    </div>
  );
}
