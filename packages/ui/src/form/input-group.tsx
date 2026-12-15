import * as React from "react";
import { cn } from "../lib/cn";

export interface InputGroupProps extends React.HTMLAttributes<HTMLDivElement> {
  size?: "sm" | "default";
}

/**
 * Connected input + button/addon container with unified surface, border, hover contrast,
 * and shared focus-within ring so paired inputs and action buttons snap together cleanly.
 */
export function InputGroup({
  size = "default",
  className,
  children,
  ...props
}: InputGroupProps) {
  return (
    <div
      data-slot="input-group"
      className={cn(
        "flex w-full min-w-0 items-center overflow-hidden rounded-xl border border-input-border bg-input transition-[border-color,background-color,box-shadow] hover:border-input-border-hover focus-within:border-ring focus-within:bg-input-focus focus-within:ring-3 focus-within:ring-ring/25",
        size === "sm" ? "h-8 rounded-lg" : "h-10",
        "[&>input]:h-full [&>input]:min-w-0 [&>input]:flex-1 [&>input]:border-0 [&>input]:bg-transparent [&>input]:shadow-none [&>input]:ring-0 [&>input]:hover:bg-transparent [&>input]:focus-visible:border-0 [&>input]:focus-visible:bg-transparent [&>input]:focus-visible:ring-0",
        "[&>[data-slot=input]]:h-full [&>[data-slot=input]]:min-w-0 [&>[data-slot=input]]:flex-1 [&>[data-slot=input]]:rounded-none [&>[data-slot=input]]:border-0 [&>[data-slot=input]]:bg-transparent [&>[data-slot=input]]:ring-0 [&>[data-slot=input]]:hover:bg-transparent [&>[data-slot=input]]:focus-visible:border-0 [&>[data-slot=input]]:focus-visible:bg-transparent [&>[data-slot=input]]:focus-visible:ring-0",
        className,
      )}
      {...props}
    >
      {children}
    </div>
  );
}

export function InputGroupAddon({
  className,
  ...props
}: React.HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      data-slot="input-group-addon"
      className={cn(
        "flex h-full shrink-0 items-center border-r border-input-border bg-surface-recessed/60 px-3 text-xs font-medium text-text-secondary select-none",
        className,
      )}
      {...props}
    />
  );
}

export function InputGroupActions({
  className,
  ...props
}: React.HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      data-slot="input-group-actions"
      className={cn(
        "flex h-full shrink-0 items-center gap-1 p-1",
        className,
      )}
      {...props}
    />
  );
}
