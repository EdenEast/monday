import {
  AlertDialog, AlertDialogBackdrop, AlertDialogClose, AlertDialogContent, AlertDialogDescription, AlertDialogTitle,
} from "@ui-sdk/react/alert-dialog";
import type { ReactNode } from "react";

/** Asks before a destructive action. */
export function Confirm({ open, setOpen, title, action, confirm, disabled, cancelLabel = "Cancel", children }: {
  open: boolean;
  setOpen: (open: boolean) => void;
  title: string;
  action: string;
  confirm: () => void;
  /** The action cannot be taken now. */
  disabled?: boolean;
  cancelLabel?: string;
  children: ReactNode;
}) {
  return (
    <AlertDialog open={open} onOpenChange={setOpen}>
      <AlertDialogBackdrop className="backdrop" />
      <AlertDialogContent className="dialog small" data-agent-hidden="">
        <AlertDialogTitle>{title}</AlertDialogTitle>
        <AlertDialogDescription>{children}</AlertDialogDescription>
        <div className="dialog-actions">
          <AlertDialogClose className="btn">{cancelLabel}</AlertDialogClose>
          <AlertDialogClose className="btn danger" disabled={disabled} onClick={confirm}>{action}</AlertDialogClose>
        </div>
      </AlertDialogContent>
    </AlertDialog>
  );
}
