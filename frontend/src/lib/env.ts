import "server-only";
import { z } from "zod";

/**
 * Server-side environment. Validated lazily (not at import time) so `next build`
 * succeeds on a machine without the runtime env; the first real request fails
 * loudly instead — the same philosophy as erserver's settings.from_env().
 *
 * Nothing here may ever reach the browser: there are deliberately no NEXT_PUBLIC_*
 * variables in this application.
 */
/** An on/off switch: on only for "1" or "true" (any case); anything else, or
 * unset, is off. A feature flag must never turn on by accident. */
const flag = () =>
  z
    .string()
    .optional()
    .transform((value) => value === "1" || value?.trim().toLowerCase() === "true");

const envSchema = z.object({
  ERSERVER_BASE_URL: z.url().default("http://localhost:8000"),
  ERSERVER_OPERATOR_TOKEN: z.string().min(1),
  ERWEB_DATABASE_URL: z.string().min(1),
  ERWEB_SESSION_SECRET: z.string().min(32),
  ERWEB_CREDENTIAL_KEY: z.string().refine((value) => Buffer.from(value, "base64").length === 32, {
    error: "ERWEB_CREDENTIAL_KEY must be 32 bytes of base64 (openssl rand -base64 32)",
  }),
  /** Which provider the deployment's own model calls go to (#1812):
   * `anthropic`, the default, on ANTHROPIC_API_KEY; or `bedrock`, Claude on
   * Amazon Bedrock signed with the pod's AWS identity (EKS Pod Identity), which
   * needs no key. An org's own key is an Anthropic key and always goes to the
   * Anthropic API, whatever this says. Read only through `aiDeployment()`. */
  ERWEB_AI_PROVIDER: z.preprocess(
    (value) => (typeof value === "string" ? value.trim().toLowerCase() || undefined : value),
    z.enum(["anthropic", "bedrock"]).default("anthropic"),
  ),
  /** The region Bedrock is called in. EKS Pod Identity sets it in every
   * container of a pod it serves, er-web's included. */
  AWS_REGION: z.string().optional(),
  ANTHROPIC_API_KEY: z.string().optional(),
  /** Test seam: the mock tier points this at a scripted /v1/messages. */
  ANTHROPIC_BASE_URL: z.url().optional(),
  /** The assistant's model on the deployment's provider: a first-party model
   * id, or with ERWEB_AI_PROVIDER=bedrock an inference-profile id. Unset, each
   * provider has its own default (`aiDeployment()`), because neither accepts
   * the other's ids. */
  ERWEB_ASSISTANT_MODEL: z.string().optional(),
  /** The model that proposes enrichment suggestions (PR 2.3). Independent of the
   * assistant model so a deployment can move one surface at a time. Same id
   * rules and defaults as ERWEB_ASSISTANT_MODEL. */
  ERWEB_ENRICH_MODEL: z.string().optional(),
  /** Where this app is reachable, for the links invite and reset emails carry,
   * and the origin the Google sign-in redirect URI is built from (#1397).
   * Server-side only: emails are composed by the server, never the browser. */
  ERWEB_PUBLIC_BASE_URL: z.string().optional(),
  ERWEB_DEMO_INVITE_ROLE_ARN: z.string().optional(),
  /** Google sign-in's OAuth client (#1397). Both OPTIONAL, and so is an empty
   * string: a deploy without them boots with Google sign-in off. Projected from
   * the `er/<env>/<ns>/erweb` Secrets Manager entry, never from a values file —
   * read them only through `googleOidcClient()` in `src/lib/auth/google-config.ts`,
   * which decides whether the client is usable at all. */
  ERWEB_OIDC_GOOGLE_CLIENT_ID: z.string().optional(),
  ERWEB_OIDC_GOOGLE_CLIENT_SECRET: z.string().optional(),
  /** Google sign-in's switch (#1399, epic #1396 rollout). Off by default: with
   * it off the button is not rendered and both SSO routes answer 404, whether
   * or not a client is configured. `googleSsoEnabled()` reads it. */
  ERWEB_GOOGLE_SSO_ENABLED: flag(),
  /** Self-serve workspaces for founders (#1400, #1402). Off by default: a
   * Google account with no invite and no account is told to ask an admin
   * instead of being offered /welcome. */
  ERWEB_SELF_SERVE_SIGNUP_ENABLED: flag(),
  /** First-run tours (#1404, #1405, epic #1396 rollout). Off by default: with
   * it off the tour engine is not mounted at all, so no coachmark, offer or
   * "Start tour" entry can render. */
  ERWEB_TOURS_ENABLED: flag(),
  /** How many self-serve workspaces may be founded per UTC day, across
   * everyone (#1402) — an abuse brake on free workspaces, beside one per
   * person and the WAF rate rule. */
  ERWEB_SIGNUP_DAILY_CAP: z.coerce.number().int().positive().default(25),
  /** TEST SEAM: the issuer to discover instead of Google's — the mock IdP in
   * `tests/mock-erserver/oidc.mjs`. Never set in a deployment; honoured only as
   * https, or as plain http on a loopback host (`googleIssuer()`). */
  ERWEB_OIDC_GOOGLE_ISSUER: z.string().optional(),
  /** The Google Workspace domain whose verified accounts are staff (#1401): the
   * ID token's `hd` claim AND the email's domain must both equal it. Lowercased
   * here so every comparison against it is exact. */
  ERWEB_STAFF_GOOGLE_DOMAIN: z
    .string()
    .min(1)
    .default("dupezero.com")
    .transform((domain) => domain.trim().toLowerCase()),
});

export type Env = z.infer<typeof envSchema>;

let cached: Env | undefined;

export function env(): Env {
  cached ??= envSchema.parse(process.env);
  return cached;
}

/**
 * The deployment's own origin, read WITHOUT validating the rest of the schema.
 *
 * `env()` is lazy precisely so `next build` succeeds on a machine with no
 * runtime environment — but `src/app/robots.ts` is **prerendered**, so it runs
 * during the build, and calling `env()` there would demand
 * ERSERVER_OPERATOR_TOKEN, ERWEB_DATABASE_URL and the two secrets at build
 * time. The Docker build sets none of them, so the whole export step fails.
 *
 * This is the one escape hatch, and it is narrow on purpose: a single optional
 * variable with nothing to validate. Anything that needs a *required* value
 * must go through `env()` and must not be prerendered.
 */
export function publicBaseUrl(): string | undefined {
  return process.env.ERWEB_PUBLIC_BASE_URL;
}
