import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "../primitives/alert-dialog";
import type { ConfirmationConfig } from "./lib/types";

interface DataTableConfirmDialogProps {
  open: boolean;
  config: ConfirmationConfig | null;
  isPending?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function DataTableConfirmDialog({
  open,
  config,
  isPending = false,
  onConfirm,
  onCancel,
}: DataTableConfirmDialogProps) {
  if (!config) return null;

  return (
    <AlertDialog open={open} onOpenChange={(next) => !next && onCancel()}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{config.title}</AlertDialogTitle>
          {config.description && (
            <AlertDialogDescription>
              {config.description}
            </AlertDialogDescription>
          )}
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel disabled={isPending} onClick={onCancel}>
            {config.cancelText ?? "Cancel"}
          </AlertDialogCancel>
          <AlertDialogAction
            variant={
              config.variant === "destructive" ? "destructive" : "default"
            }
            disabled={isPending}
            onClick={onConfirm}
          >
            {isPending ? "Working..." : (config.confirmText ?? "Confirm")}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
