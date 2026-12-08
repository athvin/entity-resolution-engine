"use client";

/** The one wording of the choice, wherever it is offered (#1847). */
export const PRODUCT_UPDATES_LABEL = "Email me product updates and tips";

/**
 * Product-update email consent (#1847): one checkbox, worded the same at
 * /welcome, /join and in Settings → Profile, so opting in and withdrawing
 * are visibly the same choice.
 *
 * Controlled, and it never defaults itself: the caller's state starts false
 * and only the person's own tick changes it. It is a native checkbox inside
 * its label, so the label is visible, the whole 44px row is the target, and
 * Space toggles it.
 */
export function ProductUpdatesCheckbox({
  checked,
  onChange,
  disabled = false,
  hint,
  testId,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean | undefined;
  /** A line under the label, e.g. where to stop. */
  hint?: string | undefined;
  testId: string;
}) {
  return (
    <label className="flex min-h-11 items-center gap-3 text-sm">
      <input
        type="checkbox"
        className="accent-brand-ink size-4 shrink-0"
        checked={checked}
        disabled={disabled}
        onChange={(event) => {
          onChange(event.target.checked);
        }}
        data-testid={testId}
      />
      <span className="grid">
        <span>{PRODUCT_UPDATES_LABEL}</span>
        {hint ? <span className="text-muted-foreground text-xs">{hint}</span> : null}
      </span>
    </label>
  );
}
