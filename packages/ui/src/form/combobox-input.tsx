import * as React from "react";
import { Popover as PopoverPrimitive } from "@base-ui/react/popover";
import { CaretUpDownIcon, CheckIcon, MagnifyingGlassIcon } from "@phosphor-icons/react";
import { cn } from "../lib/cn";
import { Input } from "../primitives/input";
import { Field } from "./field";
import { useFieldError, useFormContext } from "./form-context";

export interface ComboboxOption {
  value: string;
  label: string;
  description?: string;
}

export interface ComboboxInputProps {
  id?: string;
  name?: string;
  label?: React.ReactNode;
  hint?: React.ReactNode;
  error?: string;
  required?: boolean;
  optional?: boolean;
  disabled?: boolean;
  placeholder?: string;
  searchPlaceholder?: string;
  emptyText?: string;
  value: string;
  onChange: (value: string) => void;
  options: ComboboxOption[];
  wrapperClassName?: string;
}

export function ComboboxInput({
  id,
  name,
  label,
  hint,
  error,
  required,
  optional,
  disabled,
  placeholder = "Select an option...",
  searchPlaceholder = "Filter...",
  emptyText = "No matching options",
  value,
  onChange,
  options,
  wrapperClassName,
}: ComboboxInputProps) {
  const autoId = React.useId();
  const fieldId = id ?? autoId;
  const resolvedError = useFieldError(name, error);
  const { processing } = useFormContext();
  const [open, setOpen] = React.useState(false);
  const [query, setQuery] = React.useState("");

  const selected = options.find((o) => o.value === value);
  const filtered = React.useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return options;
    return options.filter(
      (o) =>
        o.label.toLowerCase().includes(q) ||
        o.value.toLowerCase().includes(q) ||
        o.description?.toLowerCase().includes(q),
    );
  }, [options, query]);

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
      <PopoverPrimitive.Root
        open={open}
        onOpenChange={(next) => {
          setOpen(next);
          if (!next) setQuery("");
        }}
      >
        <PopoverPrimitive.Trigger
          id={fieldId}
          type="button"
          disabled={disabled || processing}
          className={cn(
            "flex h-10 w-full items-center justify-between gap-2 rounded-xl border border-input-border bg-input px-3.5 text-left text-sm transition-[color,box-shadow,background-color,border-color] hover:border-input-border-hover hover:bg-input-hover focus-visible:border-ring focus-visible:bg-input-focus focus-visible:outline-none focus-visible:ring-3 focus-visible:ring-ring/25 disabled:opacity-50",
            resolvedError && "border-destructive",
          )}
        >
          <span className={cn("truncate", !selected && "text-text-hint")}>
            {selected ? selected.label : placeholder}
          </span>
          <CaretUpDownIcon className="size-4 shrink-0 text-muted-foreground" />
        </PopoverPrimitive.Trigger>

        <PopoverPrimitive.Portal>
          <PopoverPrimitive.Positioner
            side="bottom"
            align="start"
            sideOffset={6}
            className="isolate z-[60]"
          >
            <PopoverPrimitive.Popup className="w-[var(--anchor-width)] min-w-52 overflow-hidden rounded-xl bg-popover p-1.5 text-popover-foreground shadow-[var(--popover-shadow)] ring-1 ring-border outline-none data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 data-closed:animate-out data-closed:fade-out-0 data-closed:zoom-out-95">
              <div className="relative mb-1.5">
                <MagnifyingGlassIcon className="pointer-events-none absolute top-1/2 left-3 size-3.5 -translate-y-1/2 text-text-hint" />
                <Input
                  autoFocus
                  variant="filled"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder={searchPlaceholder}
                  className="h-8 rounded-lg pl-8 text-xs"
                />
              </div>
              <div className="max-h-60 overflow-y-auto">
                {filtered.length === 0 ? (
                  <p className="px-3 py-4 text-center text-xs text-muted-foreground">
                    {emptyText}
                  </p>
                ) : (
                  filtered.map((opt) => {
                    const isActive = opt.value === value;
                    return (
                      <button
                        key={opt.value}
                        type="button"
                        onClick={() => {
                          onChange(opt.value);
                          setOpen(false);
                          setQuery("");
                        }}
                        className={cn(
                          "flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-2 text-left text-xs transition-colors hover:bg-surface-hover",
                          isActive && "bg-surface-active font-medium",
                        )}
                      >
                        <span className="min-w-0">
                          <span className="block truncate text-foreground">
                            {opt.label}
                          </span>
                          {opt.description ? (
                            <span className="block truncate text-[11.5px] text-muted-foreground">
                              {opt.description}
                            </span>
                          ) : null}
                        </span>
                        {isActive ? (
                          <CheckIcon className="size-4 shrink-0 text-foreground dark:text-brand-accent" />
                        ) : null}
                      </button>
                    );
                  })
                )}
              </div>
            </PopoverPrimitive.Popup>
          </PopoverPrimitive.Positioner>
        </PopoverPrimitive.Portal>
      </PopoverPrimitive.Root>
    </Field>
  );
}
