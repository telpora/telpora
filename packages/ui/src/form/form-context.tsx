import * as React from "react";

export interface FormContextValue {
  errors: Record<string, string | undefined>;
  processing: boolean;
}

const FormContext = React.createContext<FormContextValue>({
  errors: {},
  processing: false,
});

export function FormProvider({
  errors = {},
  processing = false,
  children,
}: {
  errors?: Record<string, string | undefined>;
  processing?: boolean;
  children: React.ReactNode;
}) {
  const value = React.useMemo(
    () => ({ errors, processing }),
    [errors, processing],
  );
  return <FormContext.Provider value={value}>{children}</FormContext.Provider>;
}

export function useFormContext(): FormContextValue {
  return React.useContext(FormContext);
}

export function useFieldError(name?: string, explicitError?: string): string | undefined {
  const { errors } = useFormContext();
  if (explicitError !== undefined) return explicitError;
  return name ? errors[name] : undefined;
}
