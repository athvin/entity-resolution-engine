"use client";

import { usePathname, useSearchParams } from "next/navigation";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { BffRequestError } from "@/lib/api/client";
import { useSignInMethods, useUnlinkIdentity } from "@/lib/query/members";

/** What the SSO callback says about a link it just finished (`?google=`). */
const LINK_RESULT: Record<string, { text: string; failed: boolean }> = {
  linked: { text: "Google account linked.", failed: false },
  taken: {
    text: "That Google account is already linked to a different user — sign in as them to unlink it first.",
    failed: true,
  },
};

/**
 * Settings → Profile → Sign-in methods (#1399): link a Google account to the
 * account you are signed in as, or unlink one.
 *
 * Rendered only where Google sign-in is offered. Linking is a full-page
 * navigation to the start route (Google's account chooser cannot open in a
 * fetch), which brings the browser back here with `?google=linked|taken`.
 */
export function SignInMethods() {
  const methods = useSignInMethods();
  const unlink = useUnlinkIdentity();
  const pathname = usePathname();
  const searchParams = useSearchParams();

  const data = methods.data;
  if (!data?.google_available) return null;
  const google = data.identities.filter((identity) => identity.provider === "google");
  const result = LINK_RESULT[searchParams.get("google") ?? ""];
  const linkHref = `/api/auth/sso/google/start?intent=link&next=${encodeURIComponent(pathname)}`;
  const unlinkError =
    unlink.error instanceof BffRequestError
      ? unlink.error.message
      : unlink.error
        ? "that did not work — try again"
        : null;

  return (
    <Card data-testid="sign-in-methods">
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          Sign-in methods
        </CardTitle>
      </CardHeader>
      <CardContent className="flex flex-col gap-3 p-4 pt-2 text-sm lg:p-6 lg:pt-2">
        <div className="text-muted-foreground text-xs">
          Password: {data.has_password ? "set" : "none — you sign in with Google"}
        </div>
        {google.length === 0 ? (
          <div className="text-muted-foreground text-xs" data-testid="google-unlinked">
            Google: not linked
          </div>
        ) : (
          <ul className="flex flex-col gap-2">
            {google.map((identity) => (
              <li
                key={identity.id}
                className="flex flex-wrap items-center justify-between gap-2"
                data-testid="google-identity"
              >
                <span>
                  Google · <span className="font-mono text-xs">{identity.email_at_link}</span>
                </span>
                <Button
                  variant="outline"
                  size="sm"
                  disabled={unlink.isPending}
                  onClick={() => {
                    unlink.mutate(identity.id);
                  }}
                  data-testid="google-unlink"
                >
                  Unlink
                </Button>
              </li>
            ))}
          </ul>
        )}
        <div>
          <Button asChild variant="outline" data-testid="google-link">
            <a href={linkHref}>Link Google account</a>
          </Button>
        </div>
        {result && (
          <p
            className={result.failed ? "text-negative text-sm" : "text-muted-foreground text-sm"}
            role={result.failed ? "alert" : "status"}
            data-testid="google-link-result"
          >
            {result.text}
          </p>
        )}
        {unlinkError && (
          <p className="text-negative text-sm" role="alert" data-testid="google-unlink-error">
            {unlinkError}
          </p>
        )}
      </CardContent>
    </Card>
  );
}
