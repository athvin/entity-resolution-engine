import {
  boolean,
  customType,
  doublePrecision,
  index,
  integer,
  jsonb,
  pgSchema,
  primaryKey,
  text,
  timestamp,
  uniqueIndex,
} from "drizzle-orm/pg-core";

/**
 * All BFF-owned tables live in the `erweb` schema of the control-plane Postgres,
 * so nothing here can collide with erserver's own DDL (which owns `public`).
 * erserver never reads these tables; the arrow points one way.
 */
export const erweb = pgSchema("erweb");

export const roleEnum = erweb.enum("org_role", ["viewer", "steward", "admin"]);

/** Why a user is a super admin (#1398). `manual` is a grant made by hand — the
 * operator script, every super admin that predates this column (backfilled by
 * migration 0010). `google_domain` is the automatic grant to a verified Google
 * account in the staff domain (#1401), and only that kind is ever revoked
 * automatically. NULL on a super admin reads as `manual`: the safe default is the
 * one that never removes access by itself. */
export const superAdminSourceEnum = erweb.enum("super_admin_source", ["manual", "google_domain"]);

// Nullability is left to each column's own `.notNull()` rather than pinned here.
// `org_credentials` always has a sealed key so both of its columns declare it;
// `org_ai_settings` holds one only when the tenant brought a key, and pinning
// `notNull: true` on the type would have typed those reads as `Buffer` when the
// value is really `Buffer | null`.
const bytea = customType<{ data: Buffer }>({
  dataType() {
    return "bytea";
  },
});

export const users = erweb.table(
  "users",
  {
    id: text("id").primaryKey(),
    email: text("email").notNull(),
    /** NULL for a user who signed up with Google and never set a password
     * (#1398). Password login treats it exactly as a wrong password, reset never
     * mints a token for it, and a password change is refused. */
    passwordHash: text("password_hash"),
    displayName: text("display_name").notNull(),
    isSuperAdmin: boolean("is_super_admin").notNull().default(false),
    superAdminSource: superAdminSourceEnum("super_admin_source"),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
    disabledAt: timestamp("disabled_at", { withTimezone: true }),
    /** When a self-serve founder accepted the terms (#1402). NULL for everyone
     * invited or provisioned by an operator. */
    termsAcceptedAt: timestamp("terms_accepted_at", { withTimezone: true }),
    /** When this person asked for product-update email (#1847). NULL means
     * they have not — the default, and what withdrawing sets it back to. Only
     * the person changes it (the /welcome and /join checkbox, Settings →
     * Profile), and every change writes an audit row. */
    marketingOptInAt: timestamp("marketing_opt_in_at", { withTimezone: true }),
  },
  (table) => [uniqueIndex("users_email_lower_idx").on(table.email)],
);

/**
 * "This identity-provider account is that user" (#1398, frontend-design §2.4).
 *
 * Keyed on the provider's stable subject — Google's `sub` — and **never** on an
 * email address: an address can change hands, and matching on it is the
 * account-takeover vector. The email and hosted domain are recorded as they
 * were at link time, for audit and support only; nothing authenticates on them.
 *
 * A user may hold several identities, and a subject belongs to exactly one user
 * (the unique index). Deleting the user deletes its identities.
 */
export const identities = erweb.table(
  "identities",
  {
    id: text("id").primaryKey(),
    userId: text("user_id")
      .notNull()
      .references(() => users.id, { onDelete: "cascade" }),
    /** `google` only, for now. */
    provider: text("provider").notNull(),
    /** The provider's stable account id (Google `sub`). Never an email. */
    subject: text("subject").notNull(),
    emailAtLink: text("email_at_link").notNull(),
    /** Google's `hd` claim at link time; NULL for a consumer (gmail.com) account. */
    hdAtLink: text("hd_at_link"),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
    lastLoginAt: timestamp("last_login_at", { withTimezone: true }),
  },
  (table) => [
    uniqueIndex("identities_provider_subject_idx").on(table.provider, table.subject),
    index("identities_user_idx").on(table.userId),
  ],
);

export const sessions = erweb.table(
  "sessions",
  {
    id: text("id").primaryKey(),
    userId: text("user_id")
      .notNull()
      .references(() => users.id, { onDelete: "cascade" }),
    tokenHash: text("token_hash").notNull(),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
    lastSeenAt: timestamp("last_seen_at", { withTimezone: true }).notNull().defaultNow(),
    expiresAt: timestamp("expires_at", { withTimezone: true }).notNull(),
    /** The expiry never slides (#1401). Set on a session a `google_domain`
     * super admin rides, so it dies a fixed time after it was created however
     * active it is — Google does not tell us when someone leaves. */
    absoluteExpiry: boolean("absolute_expiry").notNull().default(false),
    // Impersonation state lives on the session row so it is enforced on every
    // proxied request, not just at render time (design doc §2.3).
    impersonatingOrg: text("impersonating_org"),
    impersonatedRole: roleEnum("impersonated_role"),
    impersonationExpiresAt: timestamp("impersonation_expires_at", { withTimezone: true }),
  },
  (table) => [
    uniqueIndex("sessions_token_hash_idx").on(table.tokenHash),
    index("sessions_user_idx").on(table.userId),
  ],
);

export const orgMembers = erweb.table(
  "org_members",
  {
    userId: text("user_id")
      .notNull()
      .references(() => users.id, { onDelete: "cascade" }),
    org: text("org").notNull(),
    role: roleEnum("role").notNull(),
    addedBy: text("added_by"),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    primaryKey({ columns: [table.userId, table.org] }),
    index("org_members_org_idx").on(table.org),
  ],
);

/** Which first-run tour a membership is offered (#1404): the founder's "build
 * it" (#1406) or the member's "find your way" (#1407). */
export const tourKindEnum = erweb.enum("tour_kind", ["founder", "member"]);

/**
 * First-run state, per user per workspace (#1404). "First time" is asked of a
 * (user, org) pair: someone who founded Acme and is later invited to Globex is
 * a first-timer in Globex. Written when a membership is created — by the
 * founder path (`founder`) and by accepting an invite (`member`) — and never
 * backfilled, so a membership from before this table is never offered a tour.
 * Timestamps are the server's; `last_step` is the step a tour resumes at.
 */
export const userOnboarding = erweb.table(
  "user_onboarding",
  {
    userId: text("user_id")
      .notNull()
      .references(() => users.id, { onDelete: "cascade" }),
    org: text("org").notNull(),
    tourKind: tourKindEnum("tour_kind").notNull(),
    /** The version of the tour this row was offered. Lower than the current
     * one means the tour has changed since, and is offered once more. */
    tourVersion: integer("tour_version").notNull(),
    offeredAt: timestamp("offered_at", { withTimezone: true }),
    startedAt: timestamp("started_at", { withTimezone: true }),
    completedAt: timestamp("completed_at", { withTimezone: true }),
    dismissedAt: timestamp("dismissed_at", { withTimezone: true }),
    lastStep: text("last_step"),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [primaryKey({ columns: [table.userId, table.org, table.tourKind] })],
);

/** Pending membership invitations. The user row is created at ACCEPT, not here:
 * a pre-created disabled user would occupy the unique email slot with an
 * unusable password hash and complicate re-invites. Only the token's sha256 is
 * stored — the raw token exists solely inside the emailed link. */
export const invites = erweb.table(
  "invites",
  {
    id: text("id").primaryKey(),
    org: text("org").notNull(),
    email: text("email").notNull(),
    role: roleEnum("role").notNull(),
    tokenHash: text("token_hash").notNull(),
    invitedBy: text("invited_by").notNull(),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
    expiresAt: timestamp("expires_at", { withTimezone: true }).notNull(),
    acceptedAt: timestamp("accepted_at", { withTimezone: true }),
  },
  (table) => [
    uniqueIndex("invites_token_hash_idx").on(table.tokenHash),
    index("invites_org_idx").on(table.org),
  ],
);

/** Single-use password-reset tokens; same hash-at-rest discipline as sessions. */
export const passwordResets = erweb.table(
  "password_resets",
  {
    id: text("id").primaryKey(),
    userId: text("user_id")
      .notNull()
      .references(() => users.id, { onDelete: "cascade" }),
    tokenHash: text("token_hash").notNull(),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
    expiresAt: timestamp("expires_at", { withTimezone: true }).notNull(),
    usedAt: timestamp("used_at", { withTimezone: true }),
  },
  (table) => [uniqueIndex("password_resets_token_hash_idx").on(table.tokenHash)],
);

/** Every org provisioned or registered through the UI; the super-admin directory joins
 * this with erserver's GET /v1/orgs. */
export const orgsRegistry = erweb.table(
  "orgs_registry",
  {
    org: text("org").primaryKey(),
    displayName: text("display_name").notNull(),
    provisionedByUser: text("provisioned_by_user"),
    provisionJobId: text("provision_job_id"),
    registeredAt: timestamp("registered_at", { withTimezone: true }).notNull().defaultNow(),
    notes: text("notes"),
    /** Self-serve signup (#1402): the Google `sub` that founded this workspace.
     * NULL for every workspace an operator provisioned. Unique, which is what
     * holds "one self-serve workspace per person" against concurrent submits. */
    foundedBySubject: text("founded_by_subject"),
    /** What the founder chose to resolve: `person` or `account`. */
    foundedEntityType: text("founded_entity_type"),
    /** Self-serve provisioning's own state: `provisioning` until every step is
     * done, `failed` when one did not finish (and "Try again" re-runs them),
     * `ready` after. NULL for operator-provisioned workspaces. */
    provisionState: text("provision_state"),
  },
  (table) => [uniqueIndex("orgs_registry_founded_by_subject_idx").on(table.foundedBySubject)],
);

/** AES-256-GCM-encrypted erserver API keys the BFF mints per org and role.
 * The one-time admin key from provisioning is displayed once and never stored. */
export const orgCredentials = erweb.table(
  "org_credentials",
  {
    org: text("org").notNull(),
    role: roleEnum("role").notNull(),
    keyId: text("key_id").notNull(),
    ciphertext: bytea("ciphertext").notNull(),
    nonce: bytea("nonce").notNull(),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
    rotatedAt: timestamp("rotated_at", { withTimezone: true }),
  },
  (table) => [primaryKey({ columns: [table.org, table.role] })],
);

/**
 * Per-org AI settings (V5): whether the assistant and enrichment are available
 * to this tenant, which model they use, and an optional bring-your-own key.
 *
 * **The absence of a row means "inherit the deployment default"** — it does not
 * mean disabled. A row is written only once an admin has expressed a
 * preference, so this table starts empty and every existing tenant keeps
 * exactly the behaviour it had when AI was a process-wide env var. Giving
 * `enabled` a `false` default would instead have switched AI off for every
 * tenant on deploy, which is a silent regression dressed as a migration.
 *
 * The key is sealed with the same AES-256-GCM vault as `org_credentials`, under
 * the pseudo-role `ai`. Since the real roles are `viewer|steward|admin`, the
 * AAD can never collide: a sealed erserver credential cannot be pasted into
 * this table and decrypt, nor the reverse.
 */
export const orgAiSettings = erweb.table("org_ai_settings", {
  org: text("org").primaryKey(),
  enabled: boolean("enabled").notNull(),
  /** Overrides BOTH the assistant and enrich model when set; null inherits each
   * surface's own deployment default, which is why those stay separate in env. */
  model: text("model"),
  /** Null unless the tenant brought a key. Never leaves this process. */
  ciphertext: bytea("ciphertext"),
  nonce: bytea("nonce"),
  keySetAt: timestamp("key_set_at", { withTimezone: true }),
  updatedBy: text("updated_by").notNull(),
  updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
});

/**
 * An LLM's recommendation on one review pair (V6).
 *
 * **Deliberately not a `pair_label`.** That table's unique index is
 * `(org_id, rec_a_key, rec_b_key)` with origin outside the key, and its upsert
 * rewrites `origin` and `labeled_by` — so storing a suggestion there would
 * silently overwrite a human's verdict and drop it from the training set. A
 * suggestion is not a verdict. Keeping it here also keeps the arrow to
 * er-server pointing one way, exactly as `segments` and `org_ai_settings` do.
 *
 * One row per review: a re-run REPLACES the recommendation rather than
 * appending, because a stale second opinion beside a fresh one is a question
 * the UI cannot answer. `review_id` is er-server's id and deliberately carries
 * no foreign key — reviews live in the lake and are rebuilt every reconcile,
 * so a constraint here would be unenforceable (the same call `taggings` made).
 */
export const reviewRecommendations = erweb.table(
  "review_recommendations",
  {
    org: text("org").notNull(),
    /** Review ids are lake-local, so the dataset is part of the identity.
     * `'default'` matches the name the backend sweep gives every existing
     * org's one dataset, which keeps pre-dataset rows addressable. */
    dataset: text("dataset").notNull().default("default"),
    reviewId: text("review_id").notNull(),
    verdict: text("verdict").notNull(),
    confidence: doublePrecision("confidence").notNull(),
    reasoning: text("reasoning").notNull(),
    /** Which model said it — an accuracy claim has to name its source. */
    model: text("model").notNull(),
    /** The matcher's score at the time, so a later read can see what the model saw. */
    matchProbability: doublePrecision("match_probability"),
    requestedBy: text("requested_by").notNull(),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    primaryKey({ columns: [table.org, table.dataset, table.reviewId] }),
    index("review_recommendations_org_idx").on(table.org),
  ],
);

/**
 * Metered usage, one row per billable act (O12b).
 *
 * **Metering, not billing.** There is no price here and no credit balance: the
 * pricing story is per-run on cheap compute, and a `cost` column would be a
 * number nobody could reconcile against an invoice. What a tenant needs is "how
 * much of this am I doing", which is a count.
 *
 * Append-only and never updated — a usage ledger that can be rewritten cannot
 * answer the question it exists for. Rows are summed on read rather than kept
 * as a running total, because a total is a cache and this is the source.
 *
 * `units` is deliberately generic: AI calls meter in TOKENS, verification in
 * lookups, jobs in runs. One table with a `kind` beats three tables whose
 * queries all have to be unioned to answer "what did this org do last month".
 */
export const usageEvents = erweb.table(
  "usage_events",
  {
    id: text("id").primaryKey(),
    org: text("org").notNull(),
    /** Attribution only — billing stays org-level. Null for org-wide acts. */
    dataset: text("dataset"),
    /** `ai_assistant`, `ai_enrich`, `ai_adjudicate`, … — see lib/usage/kinds. */
    kind: text("kind").notNull(),
    units: doublePrecision("units").notNull(),
    /** What `units` counts, so a reader never has to guess: "tokens", "calls". */
    unit: text("unit").notNull(),
    /** Which model or service, when there is one. Null for a plain job. */
    detail: text("detail"),
    at: timestamp("at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    // Org first, then time: every read is "this org, this window", and a
    // time-leading index would scan every tenant's rows to answer it.
    index("usage_events_org_at_idx").on(table.org, table.at),
  ],
);

/**
 * A saved view over a browsable surface (O12a).
 *
 * **Not the same thing as `segments`, and the distinction is load-bearing.** A
 * segment is a campaign artefact: a named population that an export or a
 * scheduled job acts ON. A view is a shortcut for a human — "the filter I use
 * every Monday" — and acting on it is not a thing the product does. Collapsing
 * them would mean every bookmark a steward saves becomes a target an automated
 * job might one day run against.
 *
 * `surface` scopes a view to the screen it belongs to, because a records filter
 * is meaningless on the duplicates queue. `definition` is jsonb for the reason
 * `segments.definition` is: the filter vocabulary differs per surface and will
 * grow, and a column per filter would be a migration every time.
 *
 * Shared across the ORG rather than owned by one person: a view worth saving is
 * usually worth the next steward seeing, and `created_by` records whose it was
 * without hiding it. A private-views feature can be added later; starting
 * private and going public is the harder migration.
 */
export const savedViews = erweb.table(
  "saved_views",
  {
    id: text("id").primaryKey(),
    org: text("org").notNull(),
    /** A filter is over one dataset's rows; `'default'` matches the backend
     * sweep's name for every pre-dataset org's one dataset. */
    dataset: text("dataset").notNull().default("default"),
    /** `records` | `duplicates` | `reviews` — the screen this filter belongs to. */
    surface: text("surface").notNull(),
    name: text("name").notNull(),
    definition: jsonb("definition").notNull(),
    createdBy: text("created_by").notNull(),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [
    // One name per surface per dataset: two views called "Needs review" on the
    // same screen is a picker nobody can use.
    uniqueIndex("saved_views_org_ds_surface_name_idx").on(
      table.org,
      table.dataset,
      table.surface,
      table.name,
    ),
    index("saved_views_org_ds_surface_idx").on(table.org, table.dataset, table.surface),
  ],
);

/** Saved segments over golden records (design §5.7). The definition is always
 * the inspectable structured filter — never a prompt — and deliberately limited
 * to what the read API can evaluate today (search + client conditions). */
export const segments = erweb.table(
  "segments",
  {
    id: text("id").primaryKey(),
    org: text("org").notNull(),
    /** A segment names a population in one dataset's golden records. */
    dataset: text("dataset").notNull().default("default"),
    name: text("name").notNull(),
    definition: jsonb("definition").notNull(),
    createdBy: text("created_by").notNull(),
    createdAt: timestamp("created_at", { withTimezone: true }).notNull().defaultNow(),
    updatedAt: timestamp("updated_at", { withTimezone: true }).notNull().defaultNow(),
  },
  (table) => [index("segments_org_ds_idx").on(table.org, table.dataset)],
);

/** Person-level audit, including dual-identity rows while impersonating.
 * Complements (does not replace) erserver's audit_log. */
export const audit = erweb.table(
  "audit",
  {
    id: text("id").primaryKey(),
    at: timestamp("at", { withTimezone: true }).notNull().defaultNow(),
    userId: text("user_id").notNull(),
    actingOrg: text("acting_org"),
    actingRole: text("acting_role").notNull(),
    impersonating: boolean("impersonating").notNull().default(false),
    action: text("action").notNull(),
    detail: jsonb("detail").notNull().default({}),
    /** The W3C trace id (32 lowercase hex) of the request that produced this
     *  row — the join key to the span store, and to erserver's `audit_log`,
     *  which carries the same id for the same request. Nullable: a row written
     *  outside a traced request has no honest value. */
    traceId: text("trace_id"),
    /** The browser session, read server-side from the httpOnly cookie.
     *
     *  This trail is where the session belongs and erserver's `audit_log` is
     *  deliberately not: er-server could only learn a session from a header,
     *  and `x-acting-user` is already documented as spoofable by any API-key
     *  holder by design — a sibling session header would inherit that exactly.
     *  Here the value comes from the cookie, so it is worth trusting. */
    sessionId: text("session_id"),
  },
  (table) => [
    index("audit_at_idx").on(table.at),
    index("audit_org_idx").on(table.actingOrg),
    // The two lookups a support question actually starts from: "show me this
    // session" and "what else happened in this trace".
    index("audit_session_idx").on(table.sessionId),
    index("audit_trace_idx").on(table.traceId),
  ],
);
