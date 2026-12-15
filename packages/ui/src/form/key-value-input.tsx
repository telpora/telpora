import * as React from "react";
import { PlusIcon, TrashIcon } from "@phosphor-icons/react";
import { Button } from "../primitives/button";
import { Input } from "../primitives/input";
import { Field } from "./field";
import { useFieldError, useFormContext } from "./form-context";

export interface KeyValuePair {
  key: string;
  value: string;
}

export interface KeyValueInputProps {
  id?: string;
  name?: string;
  label?: React.ReactNode;
  hint?: React.ReactNode;
  error?: string;
  required?: boolean;
  optional?: boolean;
  disabled?: boolean;
  value: KeyValuePair[];
  onChange: (next: KeyValuePair[]) => void;
  keyPlaceholder?: string;
  valuePlaceholder?: string;
  addLabel?: string;
  wrapperClassName?: string;
}

export function KeyValueInput({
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
  keyPlaceholder = "Header-Name",
  valuePlaceholder = "value",
  addLabel = "Add Row",
  wrapperClassName,
}: KeyValueInputProps) {
  const autoId = React.useId();
  const fieldId = id ?? autoId;
  const resolvedError = useFieldError(name, error);
  const { processing } = useFormContext();
  const isDisabled = Boolean(disabled || processing);

  const updateRow = (index: number, patch: Partial<KeyValuePair>) => {
    const next = value.map((item, i) => (i === index ? { ...item, ...patch } : item));
    onChange(next);
  };

  const removeRow = (index: number) => {
    onChange(value.filter((_, i) => i !== index));
  };

  const addRow = () => {
    onChange([...value, { key: "", value: "" }]);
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
      <div className="space-y-2">
        {value.map((row, idx) => (
          <div key={idx} className="flex items-center gap-2">
            <Input
              variant="filled"
              value={row.key}
              disabled={isDisabled}
              placeholder={keyPlaceholder}
              className="font-mono text-xs"
              onChange={(e) => updateRow(idx, { key: e.target.value })}
            />
            <Input
              variant="filled"
              value={row.value}
              disabled={isDisabled}
              placeholder={valuePlaceholder}
              className="font-mono text-xs"
              onChange={(e) => updateRow(idx, { value: e.target.value })}
            />
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              disabled={isDisabled}
              aria-label="Remove row"
              onClick={() => removeRow(idx)}
            >
              <TrashIcon className="size-4 text-muted-foreground" />
            </Button>
          </div>
        ))}
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={isDisabled}
          onClick={addRow}
        >
          <PlusIcon className="size-3.5" />
          <span>{addLabel}</span>
        </Button>
      </div>
    </Field>
  );
}
