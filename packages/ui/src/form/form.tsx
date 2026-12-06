import * as React from "react";
import { cn } from "../lib/cn";
import { FormProvider } from "./form-context";

export interface FormProps extends Omit<React.ComponentProps<"form">, "onSubmit"> {
  onSubmit?: (event: React.FormEvent<HTMLFormElement>) => void;
  errors?: Record<string, string | undefined>;
  processing?: boolean;
}

export function Form({
  onSubmit,
  errors = {},
  processing = false,
  className,
  children,
  ...props
}: FormProps) {
  const formRef = React.useRef<HTMLFormElement>(null);

  React.useEffect(() => {
    const firstKey = Object.keys(errors).find((k) => Boolean(errors[k]));
    if (!firstKey || !formRef.current) return;
    const target = formRef.current.querySelector<HTMLElement>(
      `[name="${CSS.escape(firstKey)}"], [aria-invalid="true"]`,
    );
    target?.focus();
  }, [errors]);

  return (
    <FormProvider errors={errors} processing={processing}>
      <form
        ref={formRef}
        noValidate
        onSubmit={(event) => {
          event.preventDefault();
          if (!processing) onSubmit?.(event);
        }}
        className={cn("flex flex-col gap-5", className)}
        {...props}
      >
        <fieldset
          disabled={processing}
          className="flex min-w-0 flex-col gap-5 border-0 p-0 m-0"
        >
          {children}
        </fieldset>
      </form>
    </FormProvider>
  );
}
