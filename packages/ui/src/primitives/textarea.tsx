import * as React from "react"
import { cva, type VariantProps } from "class-variance-authority"
import { cn } from "../lib/cn"

const textareaVariants = cva(
  "flex field-sizing-content min-h-20 w-full resize-none rounded-xl px-3.5 py-2.5 text-sm transition-[color,box-shadow,background-color,border-color] outline-none placeholder:text-text-hint focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/25 disabled:cursor-not-allowed disabled:opacity-50 aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 dark:aria-invalid:border-destructive/50 dark:aria-invalid:ring-destructive/40",
  {
    variants: {
      variant: {
        default:
          "border border-border bg-card hover:border-input-border-hover dark:bg-surface-recessed",
        filled:
          "border border-input-border bg-input hover:border-input-border-hover hover:bg-input-hover focus-visible:border-ring focus-visible:bg-input-focus",
      },
    },
    defaultVariants: {
      variant: "default",
    },
  }
)

export type TextareaProps = React.ComponentProps<"textarea"> &
  VariantProps<typeof textareaVariants>

function Textarea({ className, variant = "default", ...props }: TextareaProps) {
  return (
    <textarea
      data-slot="textarea"
      className={cn(textareaVariants({ variant }), className)}
      {...props}
    />
  )
}

export { Textarea, textareaVariants }
