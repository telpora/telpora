import { NumberInput, type NumberInputProps } from "./number-input";
import { cn } from "../lib/cn";

export interface PortInputProps
  extends Omit<NumberInputProps, "min" | "max" | "step"> {
  min?: number;
  max?: number;
}

export function PortInput({
  min = 1,
  max = 65535,
  placeholder = "5432",
  className,
  onChange,
  ...props
}: PortInputProps) {
  return (
    <NumberInput
      min={min}
      max={max}
      step={1}
      inputMode="numeric"
      placeholder={placeholder}
      className={cn("font-mono", className)}
      onChange={(next) => {
        if (next === "") {
          onChange("");
          return;
        }
        const intVal = Math.trunc(next);
        if (intVal >= 0 && intVal <= 65535) {
          onChange(intVal);
        }
      }}
      {...props}
    />
  );
}
