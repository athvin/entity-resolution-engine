"use client";

import { useState } from "react";
import { Check, Copy, Plus } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { BffRequestError } from "@/lib/api/client";
import {
  DIRECTIONS,
  PROVIDERS,
  connectionBody,
  connectionLabel,
  directionLabel,
  directionMeaning,
  s3Settings,
  type Connection,
  type ConnectionFields,
  type Direction,
  type Provider,
} from "@/lib/domain/connections";
import { TrustPolicy } from "@/components/connections/trust-policy";
import { useCreateConnection } from "@/lib/query/connections";
import { cn } from "@/lib/utils";

const EMPTY: Omit<ConnectionFields, "provider" | "directions"> = {
  name: "",
  display_name: "",
  bucket: "",
  prefix: "",
  region: "",
  role_arn: "",
  instance_url: "",
  client_id: "",
  client_secret: "",
};

function Field({
  id,
  label,
  hint,
  children,
}: {
  id: string;
  label: string;
  hint?: string;
  children: React.ReactNode;
}) {
  return (
    <div className="grid min-w-0 content-start gap-1.5">
      <Label htmlFor={id}>{label}</Label>
      {children}
      {hint && <p className="text-muted-foreground text-xs">{hint}</p>}
    </div>
  );
}

/**
 * What to do after an S3 connection is saved: er-server generated the
 * external ID, and the customer's role trusts this system only once its
 * trust policy names that ID and this deployment's principal (#1662). The ID
 * is shown, not hidden — an external ID guards against the confused deputy,
 * it is not a secret.
 */
function Created({ org, connection }: { org: string; connection: Connection }) {
  const s3 = s3Settings(connection);
  const [copied, setCopied] = useState(false);
  return (
    <div
      className="bg-muted/50 flex flex-col gap-2 rounded-md border p-3 text-sm"
      data-testid="connection-created"
      role="status"
    >
      <p>
        <span className="font-medium">{connectionLabel(connection)}</span> is saved.{" "}
        {s3
          ? "Before you test it, let this system assume the role: its trust policy names this external ID as the sts:ExternalId condition."
          : "Test it to check the credentials reach your org."}
      </p>
      {s3 && (
        <div className="flex flex-wrap items-center gap-2">
          <code className="bg-background rounded border px-2 py-1 font-mono text-xs break-all">
            {s3.external_id}
          </code>
          <Button
            variant="outline"
            data-testid="connection-copy-external-id"
            onClick={() => {
              void navigator.clipboard
                .writeText(s3.external_id)
                .then(() => {
                  setCopied(true);
                })
                .catch(() => {
                  setCopied(false);
                });
            }}
          >
            {copied ? <Check /> : <Copy />} {copied ? "Copied" : "Copy"}
          </Button>
        </div>
      )}
      {s3 && <TrustPolicy org={org} externalId={s3.external_id} />}
    </div>
  );
}

/**
 * Add a connection: S3 or Salesforce, the directions it may carry, and the
 * provider's settings. Only presence is checked before sending; er-server
 * judges each value's shape and its refusal is shown in its own words.
 */
export function ConnectionForm({ org }: { org: string }) {
  const create = useCreateConnection(org);
  const [provider, setProvider] = useState<Provider>("s3");
  const [directions, setDirections] = useState<Direction[]>(["ingress", "egress"]);
  const [fields, setFields] = useState(EMPTY);
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<Connection | null>(null);

  function input(key: keyof typeof EMPTY) {
    return {
      id: `connection-${key.replaceAll("_", "-")}`,
      name: key,
      value: fields[key],
      "data-testid": `connection-${key.replaceAll("_", "-")}`,
      autoComplete: "off",
      spellCheck: false,
      onChange: (event: React.ChangeEvent<HTMLInputElement>) => {
        const value = event.target.value;
        setFields((current) => ({ ...current, [key]: value }));
      },
    };
  }

  return (
    <Card data-testid="connection-new">
      <CardHeader className="p-4 pb-1 lg:p-6 lg:pb-2">
        <CardTitle className="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          Add a connection
        </CardTitle>
        <CardDescription>
          Set it up once here, then attach it to a dataset on that dataset&apos;s Pipeline.
        </CardDescription>
      </CardHeader>
      <CardContent className="p-4 pt-2 lg:p-6 lg:pt-2">
        <form
          method="post"
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            setError(null);
            setCreated(null);
            const built = connectionBody({ ...fields, provider, directions });
            if (!built.ok) {
              setError(built.error);
              return;
            }
            create
              .mutateAsync(built.body)
              .then((made) => {
                setCreated(made);
                setFields(EMPTY);
              })
              .catch((cause: unknown) => {
                setError(cause instanceof BffRequestError ? cause.message : "that did not work");
              });
          }}
        >
          <fieldset className="grid gap-2">
            <legend className="mb-1.5 text-sm font-medium">Provider</legend>
            <div className="grid gap-2 sm:grid-cols-2">
              {PROVIDERS.map((option) => (
                <label
                  key={option.key}
                  className={cn(
                    "flex min-h-11 cursor-pointer items-start gap-3 rounded-md border p-3 text-sm",
                    provider === option.key && "border-brand bg-brand-subtle",
                  )}
                >
                  <input
                    type="radio"
                    name="provider"
                    value={option.key}
                    checked={provider === option.key}
                    data-testid={`connection-provider-${option.key}`}
                    className="accent-brand mt-0.5 size-4 shrink-0"
                    onChange={() => {
                      setProvider(option.key);
                      setError(null);
                    }}
                  />
                  <span className="flex flex-col gap-0.5">
                    <span className="font-medium">{option.label}</span>
                    <span className="text-muted-foreground text-xs">{option.how}</span>
                  </span>
                </label>
              ))}
            </div>
          </fieldset>

          <div className="grid gap-3 sm:grid-cols-2">
            <Field
              id="connection-name"
              label="Name"
              hint="A handle for API calls, unique in this organisation."
            >
              <Input
                {...input("name")}
                placeholder={provider === "s3" ? "acme-drops" : "acme-prod"}
              />
            </Field>
            <Field id="connection-display-name" label="Label (optional)" hint="What the app shows.">
              <Input
                {...input("display_name")}
                placeholder={provider === "s3" ? "Acme drop bucket" : "Acme production"}
              />
            </Field>
          </div>

          <fieldset className="grid gap-2">
            <legend className="mb-1.5 text-sm font-medium">Directions</legend>
            <div className="flex flex-wrap gap-x-6 gap-y-2">
              {DIRECTIONS.map((direction) => (
                <label
                  key={direction}
                  className="flex min-h-11 items-center gap-2 text-sm lg:min-h-0"
                >
                  <input
                    type="checkbox"
                    className="accent-brand size-4 shrink-0"
                    data-testid={`connection-direction-${direction}`}
                    checked={directions.includes(direction)}
                    onChange={(event) => {
                      const on = event.target.checked;
                      setDirections((current) =>
                        on ? [...current, direction] : current.filter((d) => d !== direction),
                      );
                    }}
                  />
                  <span>
                    <span className="font-medium">{directionLabel(direction)}</span>{" "}
                    <span className="text-muted-foreground">— {directionMeaning(direction)}</span>
                  </span>
                </label>
              ))}
            </div>
          </fieldset>

          {provider === "s3" ? (
            <fieldset className="grid gap-3 sm:grid-cols-2" data-testid="connection-s3-fields">
              <legend className="sr-only">Amazon S3 settings</legend>
              <Field id="connection-bucket" label="Bucket">
                <Input {...input("bucket")} placeholder="acme-tenant-drops" />
              </Field>
              <Field
                id="connection-prefix"
                label="Prefix (optional)"
                hint="Everything this connection reads or writes stays under it."
              >
                <Input {...input("prefix")} placeholder="tenants/acme" />
              </Field>
              <Field id="connection-region" label="Region">
                <Input {...input("region")} placeholder="us-east-1" />
              </Field>
              <Field
                id="connection-role-arn"
                label="Role ARN"
                hint="A role in your account this system assumes. No access key is stored."
              >
                <Input
                  {...input("role_arn")}
                  placeholder="arn:aws:iam::123456789012:role/er-ingest"
                />
              </Field>
            </fieldset>
          ) : (
            <fieldset
              className="grid gap-3 sm:grid-cols-2"
              data-testid="connection-salesforce-fields"
            >
              <legend className="sr-only">Salesforce settings</legend>
              <Field
                id="connection-instance-url"
                label="My Domain URL"
                hint="Your org's https address, a sandbox's included."
              >
                <Input
                  {...input("instance_url")}
                  type="url"
                  placeholder="https://acme.my.salesforce.com"
                />
              </Field>
              <Field id="connection-client-id" label="Consumer key" hint="From the connected app.">
                <Input {...input("client_id")} />
              </Field>
              <Field
                id="connection-client-secret"
                label="Consumer secret"
                hint="Stored encrypted and never shown again, here or anywhere else."
              >
                <Input {...input("client_secret")} type="password" />
              </Field>
            </fieldset>
          )}

          <div className="flex flex-wrap items-center gap-3">
            <Button type="submit" disabled={create.isPending} data-testid="connection-create">
              <Plus /> {create.isPending ? "Adding…" : "Add connection"}
            </Button>
            {error && (
              <p className="text-negative text-sm" role="alert" data-testid="connection-error">
                {error}
              </p>
            )}
          </div>
          {created && <Created org={org} connection={created} />}
        </form>
      </CardContent>
    </Card>
  );
}
