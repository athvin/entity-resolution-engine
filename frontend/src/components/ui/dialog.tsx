"use client";

import * as React from "react";
import * as DialogPrimitive from "@radix-ui/react-dialog";
import { X } from "lucide-react";

import { cn } from "@/lib/utils";

const Dialog = DialogPrimitive.Root;
const DialogTrigger = DialogPrimitive.Trigger;
const DialogPortal = DialogPrimitive.Portal;
const DialogClose = DialogPrimitive.Close;

function DialogOverlay({
  className,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Overlay>) {
  return (
    <DialogPrimitive.Overlay
      className={cn(
        // The house dialog motion, shared with the hand-rolled dialogs'
        // entrance: the scrim fades in, and out again on close.
        "bg-foreground/50 motion-safe:data-[state=closed]:animate-fade-out motion-safe:data-[state=open]:animate-scrim-in fixed inset-0 z-50",
        className,
      )}
      {...props}
    />
  );
}

function DialogContent({
  className,
  children,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Content>) {
  return (
    <DialogPortal>
      <DialogOverlay />
      <DialogPrimitive.Content
        className={cn(
          // Lifts in and drops out. The keyframes move `transform`, which
          // composes with the `translate` Tailwind centres it with, so the
          // dialog animates about its centre. Radix holds a closing dialog
          // until the exit ends, and Escape mid-entrance simply reverses it.
          // `motion-safe:`, so a reader who asked for less motion gets no
          // animation at all rather than the global clamp's 0.01ms one: even
          // that put the dialog on a composited layer long enough to move its
          // text a pixel in a reduced-motion screenshot.
          "bg-background motion-safe:data-[state=closed]:animate-lift-out motion-safe:data-[state=open]:animate-dialog-in fixed top-1/2 left-1/2 z-50 flex max-h-[85dvh] w-full max-w-4xl -translate-x-1/2 -translate-y-1/2 flex-col gap-4 overflow-y-auto rounded-xl border p-6 shadow-lg",
          className,
        )}
        {...props}
      >
        {children}
        <DialogPrimitive.Close
          className="text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:ring-ring absolute top-4 right-4 flex size-11 items-center justify-center rounded-md focus-visible:ring-2 focus-visible:outline-none"
          aria-label="Close"
        >
          <X className="size-4" aria-hidden />
        </DialogPrimitive.Close>
      </DialogPrimitive.Content>
    </DialogPortal>
  );
}

/**
 * A bottom sheet below `lg` and a centred modal from `lg` up, for a dialog a
 * phone reaches with its thumb (#1378). The content centres itself, so the
 * sheet is restated here: pinned 1rem off the bottom, as wide as the screen
 * less the same margin, lifting in from below on both breakpoints (the
 * entrance moves `transform`, which composes with these `translate`s).
 */
const DIALOG_SHEET =
  "top-auto bottom-4 w-[calc(100%-2rem)] translate-y-0 lg:top-1/2 lg:bottom-auto lg:w-full lg:-translate-y-1/2";

function DialogHeader({ className, ...props }: React.ComponentProps<"div">) {
  return <div className={cn("flex flex-col gap-1.5 text-left", className)} {...props} />;
}

function DialogFooter({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      className={cn("flex flex-col-reverse gap-2 sm:flex-row sm:justify-end", className)}
      {...props}
    />
  );
}

function DialogTitle({ className, ...props }: React.ComponentProps<typeof DialogPrimitive.Title>) {
  return (
    <DialogPrimitive.Title
      className={cn("text-lg leading-none font-semibold", className)}
      {...props}
    />
  );
}

function DialogDescription({
  className,
  ...props
}: React.ComponentProps<typeof DialogPrimitive.Description>) {
  return (
    <DialogPrimitive.Description
      className={cn("text-muted-foreground text-sm", className)}
      {...props}
    />
  );
}

export {
  DIALOG_SHEET,
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogOverlay,
  DialogPortal,
  DialogTitle,
  DialogTrigger,
};
