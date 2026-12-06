import type { components } from "@/lib/api/schema";

/**
 * Connections (#1604) as the app reads them: one org-scoped object for every
 * provider, set up once and attached to any number of datasets (#1608).
 *
 * Pure and React-free, so both the Connections page and the dataset's
 * Pipeline read the same words for the same facts, and the tests import it
 * directly.
 */

/** One connection as er-server lists it: never its credentials. */
export type Connection = components["schemas"]["ConnectionItem"];

/** What `POST …/connections/{id}/test` found. */
export type ConnectionTested = components["schemas"]["ConnectionTested"];

export type Provider = "s3" | "salesforce";
export type Direction = "ingress" | "egress";

/** The directions in their canonical order — er-server's `DIRECTIONS`. */
export const DIRECTIONS: readonly Direction[] = ["ingress", "egress"];

export const PROVIDERS: readonly { key: Provider; label: string; how: string }[] = [
  {
    key: "s3",
    label: "Amazon S3",
    how: "A bucket and prefix, reached by assuming a role in your AWS account",
  },
  {
    key: "salesforce",
    label: "Salesforce",
    how: "Your org's My Domain, reached with a connected app's client credentials",
  },
];

/** A provider's name, or the server's own word for one this build has not met. */
export function providerLabel(provider: string): string {
  return PROVIDERS.find((p) => p.key === provider)?.label ?? provider;
}

/**
 * A direction as the badge says it. "In" and "Out", the words the
 * /integrations board uses for the two sides of a dataset, with the server's
 * word kept for the title.
 */
export function directionLabel(direction: string): string {
  if (direction === "ingress") return "In";
  if (direction === "egress") return "Out";
  return direction;
}

/** What a direction means for a dataset, in a sentence fragment. */
export function directionMeaning(direction: string): string {
  if (direction === "ingress") return "can feed a dataset";
  if (direction === "egress") return "can receive a dataset's results";
  return direction;
}

/** The label to show: the human one when it was given, else the handle. */
export function connectionLabel(connection: Pick<Connection, "name" | "display_name">): string {
  const label = connection.display_name?.trim();
  return label ? label : connection.name;
}

/** Whether a connection may carry data in `direction`. */
export function carries(connection: Pick<Connection, "directions">, direction: Direction): boolean {
  return connection.directions.includes(direction);
}

/** An S3 connection's settings, read defensively: `settings` is untyped JSON. */
export interface S3Settings {
  bucket: string;
  prefix: string;
  region: string;
  role_arn: string;
  external_id: string;
  /**
   * Read with this system's own access rather than a role in the
   * customer's account: the connection an operator's bucket configuration
   * is converged into (#1606, `"identity": "host"`). No tenant can create
   * or change one.
   */
  host_identity: boolean;
}

function text(value: unknown): string {
  return typeof value === "string" ? value : "";
}

export function s3Settings(
  connection: Pick<Connection, "provider" | "settings">,
): S3Settings | null {
  if (connection.provider !== "s3") return null;
  const raw = connection.settings;
  if (typeof raw !== "object" || raw === null) return null;
  const s = raw as Record<string, unknown>;
  return {
    bucket: text(s.bucket),
    prefix: text(s.prefix),
    region: text(s.region),
    role_arn: text(s.role_arn),
    external_id: text(s.external_id),
    host_identity: s.identity === "host",
  };
}

/**
 * Who an S3 connection's role must trust (#1662), as er-server serves it at
 * `GET …/connections/aws-principal`: this deployment's AWS account, narrowed
 * to its own roles.
 */
export interface AwsPrincipal {
  /** `Principal.AWS`: `arn:aws:iam::<account>:root`. */
  principal: string;
  /** The `aws:PrincipalArn` the policy accepts, e.g. `arn:aws:iam::<account>:role/er-prod-*`. */
  principal_arn_like: string;
}

/**
 * The trust policy an S3 connection's role needs: `sts:AssumeRole` for this
 * deployment's account, only from its own roles and only with this
 * connection's external ID. Pretty-printed, because it is pasted into the
 * IAM console as it stands.
 */
export function trustPolicy(aws: AwsPrincipal, externalId: string): string {
  return JSON.stringify(
    {
      Version: "2012-10-17",
      Statement: [
        {
          Effect: "Allow",
          Principal: { AWS: aws.principal },
          Action: "sts:AssumeRole",
          Condition: {
            StringEquals: { "sts:ExternalId": externalId },
            ArnLike: { "aws:PrincipalArn": aws.principal_arn_like },
          },
        },
      ],
    },
    null,
    2,
  );
}

/** The host of a URL, or the text itself when it is not one. */
export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

/**
 * Where a connection points, in one line: `s3://bucket/prefix` for S3, the
 * My Domain host for Salesforce. That is what tells two connections of one
 * provider apart.
 */
export function connectionTarget(
  connection: Pick<Connection, "provider" | "settings" | "instance_url">,
): string | null {
  const s3 = s3Settings(connection);
  if (s3) {
    const prefix = s3.prefix.replace(/^\/+|\/+$/g, "");
    return prefix ? `s3://${s3.bucket}/${prefix}/` : `s3://${s3.bucket}/`;
  }
  if (connection.provider === "salesforce" && connection.instance_url) {
    return hostOf(connection.instance_url);
  }
  return null;
}

export type HealthTone = "positive" | "negative" | "neutral";

export interface Health {
  tone: HealthTone;
  /** The state in words: the chip's label. */
  label: string;
  /** What the test found, in the server's words, when it has run. */
  detail: string | null;
  /** When it last ran. */
  at: string | null;
}

/**
 * A connection's health is its last test, and nothing else: there is no
 * background probe, so a connection that was never tested says so rather than
 * looking healthy.
 */
export function connectionHealth(
  connection: Pick<Connection, "last_checked_at" | "last_check_ok" | "last_check_detail">,
): Health {
  const at = connection.last_checked_at ?? null;
  const detail = connection.last_check_detail ?? null;
  if (at === null || connection.last_check_ok === null || connection.last_check_ok === undefined) {
    return { tone: "neutral", label: "Not tested", detail: null, at: null };
  }
  return connection.last_check_ok
    ? { tone: "positive", label: "Test passed", detail, at }
    : { tone: "negative", label: "Test failed", detail, at };
}

/** The fields the create form collects. Every value is the raw input text. */
export interface ConnectionFields {
  provider: Provider;
  name: string;
  display_name: string;
  directions: readonly Direction[];
  // S3
  bucket: string;
  prefix: string;
  region: string;
  role_arn: string;
  // Salesforce
  instance_url: string;
  client_id: string;
  client_secret: string;
}

export interface ConnectionBody {
  provider: Provider;
  name: string;
  display_name?: string;
  directions: Direction[];
  settings?: { bucket: string; prefix: string; region: string; role_arn: string };
  instance_url?: string;
  client_id?: string;
  client_secret?: string;
}

export type ConnectionBodyResult =
  { ok: true; body: ConnectionBody } | { ok: false; error: string };

/**
 * The create body, or the first thing missing from it.
 *
 * Only presence is checked here. The shapes — a bucket name, a region, a role
 * ARN, an https My Domain — are er-server's to judge, and its 422 names the
 * field and the shape it wanted, so a weaker copy of that check here would
 * only disagree with it. `provider` is always sent: without it er-server
 * answers in the pre-#1604 Salesforce shape, which has no directions.
 */
export function connectionBody(fields: ConnectionFields): ConnectionBodyResult {
  const name = fields.name.trim();
  if (!name) return { ok: false, error: "Give the connection a name." };
  if (fields.directions.length === 0) {
    return { ok: false, error: "Choose at least one direction: in, out or both." };
  }
  const directions = DIRECTIONS.filter((d) => fields.directions.includes(d));
  const display = fields.display_name.trim();
  const base = {
    provider: fields.provider,
    name,
    directions,
    ...(display ? { display_name: display } : {}),
  };
  if (fields.provider === "s3") {
    const settings = {
      bucket: fields.bucket.trim(),
      prefix: fields.prefix.trim(),
      region: fields.region.trim(),
      role_arn: fields.role_arn.trim(),
    };
    for (const [key, label] of [
      ["bucket", "bucket"],
      ["region", "region"],
      ["role_arn", "role ARN"],
    ] as const) {
      if (!settings[key]) return { ok: false, error: `The ${label} is required.` };
    }
    return { ok: true, body: { ...base, settings } };
  }
  const instance_url = fields.instance_url.trim();
  const client_id = fields.client_id.trim();
  const client_secret = fields.client_secret.trim();
  if (!instance_url) return { ok: false, error: "The My Domain URL is required." };
  if (!client_id) return { ok: false, error: "The consumer key is required." };
  if (!client_secret) return { ok: false, error: "The consumer secret is required." };
  return { ok: true, body: { ...base, instance_url, client_id, client_secret } };
}
