import {
  AlertDialog, AlertDialogBackdrop, AlertDialogClose, AlertDialogContent, AlertDialogDescription, AlertDialogTitle,
} from "@ui-sdk/react/alert-dialog";
import type { ReactNode } from "react";

/** Asks before an action that cannot be undone: red when it destroys, plain when it replaces. */
export function Confirm({ open, setOpen, title, action, confirm, disabled, cancelLabel = "Cancel", tone = "danger", children }: {
  open: boolean;
  setOpen: (open: boolean) => void;
  title: string;
  action: string;
  confirm: () => void;
  /** The action cannot be taken now. */
  disabled?: boolean;
  cancelLabel?: string;
  tone?: "danger" | "primary";
  /** May hold controls, such as a model picker. */
  children: ReactNode;
}) {
  return (
    <AlertDialog open={open} onOpenChange={setOpen}>
      <AlertDialogBackdrop className="backdrop" />
      <AlertDialogContent className="dialog small" data-agent-hidden="">
        <AlertDialogTitle>{title}</AlertDialogTitle>
        <AlertDialogDescription render={<div className="confirm-body" />}>{children}</AlertDialogDescription>
        <div className="dialog-actions">
          <AlertDialogClose className="btn">{cancelLabel}</AlertDialogClose>
          <AlertDialogClose className={`btn ${tone}`} disabled={disabled} onClick={confirm}>{action}</AlertDialogClose>
        </div>
      </AlertDialogContent>
    </AlertDialog>
  );
}
