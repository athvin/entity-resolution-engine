"use client";

import { useState } from "react";
import { Check, Copy } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { BffRequestError } from "@/lib/api/client";
import { trustPolicy } from "@/lib/domain/connections";
import { useAwsPrincipal } from "@/lib/query/connections";

/**
 * The trust policy an S3 connection's role needs (#1662): this deployment's
 * account as the principal, only from its own roles, only with this
 * connection's external ID. The principal comes from er-server, which reads
 * it from the deployment's configuration; a deployment without one says so
 * here instead of showing a policy that nothing would ever satisfy.
 */
export function TrustPolicy({ org, externalId }: { org: string; externalId: string }) {
  const aws = useAwsPrincipal(org);
  const [copied, setCopied] = useState(false);

  if (aws.isPending) return <Skeleton className="h-24" />;
  if (aws.isError) {
    const unconfigured = aws.error instanceof BffRequestError && aws.error.status === 503;
    return (
      <p className="text-muted-foreground text-xs" data-testid="trust-policy-unavailable">
        {unconfigured
          ? "This deployment is not set up to assume a role in your account yet, so there is no principal to trust and the connection cannot be tested."
          : "The principal to trust could not be loaded — reload to try again."}
      </p>
    );
  }

  const policy = trustPolicy(aws.data, externalId);
  return (
    <div className="flex min-w-0 flex-col gap-2" data-testid="trust-policy">
      <p className="text-xs">
        Give the role this trust policy. It lets this system&apos;s own roles (
        <code className="font-mono break-all">{aws.data.principal_arn_like}</code>) assume it, and
        only with this connection&apos;s external ID.
      </p>
      <pre
        className="bg-background max-w-full overflow-x-auto rounded border p-2 font-mono text-xs"
        data-testid="trust-policy-document"
      >
        {policy}
      </pre>
      <div>
        <Button
          variant="outline"
          data-testid="trust-policy-copy"
          onClick={() => {
            void navigator.clipboard
              .writeText(policy)
              .then(() => {
                setCopied(true);
              })
              .catch(() => {
                setCopied(false);
              });
          }}
        >
          {copied ? <Check /> : <Copy />} {copied ? "Copied" : "Copy trust policy"}
        </Button>
      </div>
    </div>
  );
}
