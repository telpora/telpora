import * as React from "react";
import { CircleNotchIcon } from "@phosphor-icons/react";
import { Button } from "../primitives/button";
import { useFormContext } from "./form-context";

export interface SubmitButtonProps extends React.ComponentProps<typeof Button> {
  loading?: boolean;
  loadingLabel?: React.ReactNode;
}

export function SubmitButton({
  loading,
  loadingLabel,
  disabled,
  children,
  ...props
}: SubmitButtonProps) {
  const { processing } = useFormContext();
  const isBusy = loading ?? processing;

  return (
    <Button type="submit" disabled={disabled || isBusy} {...props}>
      {isBusy ? (
        <CircleNotchIcon size={16} className="animate-spin" aria-hidden="true" />
      ) : null}
      {isBusy && loadingLabel ? loadingLabel : children}
    </Button>
  );
}
