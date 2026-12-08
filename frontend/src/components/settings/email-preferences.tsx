"use client";

import { useState } from "react";

import { ProductUpdatesCheckbox } from "@/components/auth/product-updates-checkbox";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { BffRequestError } from "@/lib/api/client";
import { useEmailPreferences, useSetEmailPreferences } from "@/lib/query/members";

export interface EmailPreferencesViewProps {
  /** Null until the current choice has loaded. */
  productUpdates: boolean | null;
  busy: boolean;
  /** What the last change did, in the house voice; null before any. */
  saved: string | null;
  failure: string | null;
  onChange: (productUpdates: boolean) => void;
}

/**
 * Settings → Profile → Email (#1847): the same "Email me product updates and
 * tips" choice the person saw at /welcome or /join, so withdrawing is exactly
 * as easy as opting in was. Service email is not part of it.
 */
export function EmailPreferencesView({
  productUpdates,
  busy,
  saved,
  failure,
  onChange,
}: EmailPreferencesViewProps) {
  return (
    <Card data-testid="email-preferences">
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          Email
        </CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-1 p-4 pt-2 text-sm lg:p-6 lg:pt-2">
        <ProductUpdatesCheckbox
          checked={productUpdates === true}
          disabled={productUpdates === null || busy}
          onChange={onChange}
          hint="Invitations, password resets and security notices are sent either way."
          testId="email-product-updates"
        />
        <p
          className="text-muted-foreground min-h-4 text-xs"
          role="status"
          data-testid="email-preferences-saved"
        >
          {saved ?? ""}
        </p>
        {failure && (
          <p className="text-negative text-sm" role="alert" data-testid="email-preferences-error">
            {failure}
          </p>
        )}
      </CardContent>
    </Card>
  );
}

/** The view, wired to `/api/me/email-preferences`. */
export function EmailPreferences() {
  const preferences = useEmailPreferences();
  const update = useSetEmailPreferences();
  const [saved, setSaved] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  // The box follows the press at once and holds it while the change is
  // saved; a refusal puts it back to what the server holds.
  const [pressed, setPressed] = useState<boolean | null>(null);

  return (
    <EmailPreferencesView
      productUpdates={pressed ?? preferences.data?.product_updates ?? null}
      busy={update.isPending}
      saved={saved}
      failure={failure}
      onChange={(productUpdates) => {
        setSaved(null);
        setFailure(null);
        setPressed(productUpdates);
        update.mutate(productUpdates, {
          onSuccess: (data) => {
            setSaved(
              data.product_updates
                ? "Saved — we'll email you product updates and tips."
                : "Saved — no more product update emails.",
            );
          },
          onError: (cause) => {
            setFailure(
              cause instanceof BffRequestError ? cause.message : "that did not work — try again",
            );
          },
          onSettled: () => {
            setPressed(null);
          },
        });
      }}
    />
  );
}
