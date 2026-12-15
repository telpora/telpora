import * as React from "react";
import { MagnifyingGlassIcon, XIcon } from "@phosphor-icons/react";
import { cn } from "../lib/cn";
import { Input } from "../primitives/input";

export interface SearchInputProps
  extends Omit<React.ComponentProps<"input">, "onChange" | "value" | "size"> {
  value: string;
  onChange: (value: string) => void;
  shortcut?: string;
  size?: "sm" | "default";
  surface?: "filled" | "card";
  wrapperClassName?: string;
}

export function SearchInput({
  value,
  onChange,
  placeholder = "Search...",
  shortcut,
  size = "default",
  surface = "filled",
  wrapperClassName,
  className,
  ...props
}: SearchInputProps) {
  return (
    <div className={cn("relative min-w-0", wrapperClassName)}>
      <MagnifyingGlassIcon
        size={15}
        className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-text-hint"
      />
      <Input
        variant="filled"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        className={cn(
          size === "sm" ? "h-8 rounded-lg pr-8 pl-8.5 text-xs" : "h-9 rounded-xl pr-9 pl-9 text-xs",
          surface === "card" &&
            "border-border-subtle bg-card hover:border-input-border-hover hover:bg-card focus-visible:border-ring focus-visible:bg-card",
          className,
        )}
        {...props}
      />
      {value ? (
        <button
          type="button"
          aria-label="Clear search"
          onClick={() => onChange("")}
          className="absolute top-1/2 right-2 -translate-y-1/2 rounded-md p-1 text-text-hint transition-colors hover:bg-surface-hover hover:text-foreground"
        >
          <XIcon size={13} />
        </button>
      ) : shortcut ? (
        <kbd className="pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 rounded-md bg-surface-recessed px-1.5 py-0.5 font-mono text-[10px] font-medium text-text-hint">
          {shortcut}
        </kbd>
      ) : null}
    </div>
  );
}
