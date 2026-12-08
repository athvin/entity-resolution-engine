import "server-only";
import { ulid } from "ulidx";

import { hashPassword } from "@/lib/auth/password";
import { env } from "@/lib/env";
import { seal } from "./crypto";
import type { Db } from "./index";
import * as schema from "./schema";

/**
 * Deterministic identities for the mock-backed Playwright tier (PGlite only —
 * installed when ERWEB_TEST_FIXTURES=1). The org's "erserver keys" are fake:
 * the mock erserver accepts any bearer, so the vault round-trip is still real.
 */
export const TEST_PASSWORD = "password-123!";

export const TEST_USERS = {
  superAdmin: "root@er.dev",
  admin: "admin@acme.dev",
  steward: "steward@acme.dev",
  viewer: "viewer@acme.dev",
} as const;

export const TEST_ORG = "acme-dev";
/** Orgs reserved for tests that MUTATE state, one per Playwright device project,
 * so parallel projects never race each other and the pixel-compared acme-dev
 * fixtures stay byte-stable. */
export const TEST_ORG_MUTABLE = "mutable-dev"; // desktop-chromium
/** The wizard journey publishes config, so it gets its own org per project —
 * a published sources change on a shared triage org would race the config
 * studio's tier assertions. */
export const TRIAGE_ORGS = [
  "mutable-dev",
  "mutable-ios",
  "mutable-android",
  "fresh-dev",
  "wizard-dev",
  "wizard-ios",
  "wizard-android",
  // The draft-only workspace keeps its published version through parallel saves.
  "source-drafts-dev",
  "source-upload-dev",
  "replacement-dev",
  "replacement-ios",
  "replacement-android",
  // The select-all journey resolves its whole 130-review queue in one action,
  // so it gets a private org like every other mutating flow.
  "selectall-dev",
  // Starting a run from the palette occupies the org's single writer slot, so
  // it cannot share one with the Runs page's own Run-now test: whichever ran
  // second would find the button correctly disabled and fail.
  "palette-dev",
  // Starting a run takes the org's ONE writer slot, so the segment-scoping test
  // cannot share an org with the Runs page's own Run-now test: whichever ran
  // second would find the button correctly disabled. Same reason as
  // `palette-dev`.
  "segment-dev",
  // Drafting a config from a description (V7) APPENDS a version, so it cannot
  // share an org with the publish journeys that assert "v2 published" and
  // click `diff-2` — an extra draft shifts both. Membership has to be granted
  // HERE as well as in the mock's own org list: the mock knowing an org does
  // not make the BFF's session a member of it, which is a 404 that reads as a
  // missing page.
  "configai-dev",
  // The model registry: activating a version ARCHIVES the one it replaces, so
  // a project that activates would flip the state another project is asserting
  // — all three share one mock server.
  "models-dev",
  "models-ios",
  "models-android",
  // The account/org-entity tenant: its config declares `entity_type: account`,
  // so the UI reads the company/domain vocabulary. The account spec is
  // read-only (duplicates view + wizard up to the Map step, no publish), so a
  // single shared org is race-safe and is never pixel-compared.
  "orgs-dev",
  // The multi-dataset tenants: two datasets each, so the switcher, the manage
  // table and the org-home dispatcher have a real choice to make. One per
  // device project because creating and suspending datasets mutates the
  // shared mock, exactly like the registry and the tag vocabulary above.
  "datasets-dev",
  "datasets-ios",
  "datasets-android",
  // Creating a tag changes the vocabulary every other test on that org sees.
  "tags-dev",
  "tags-ios",
  "tags-android",
  // Recording a verdict REMOVES the pair from the labelling queue (the server
  // excludes already-labelled pairs), so a project that labels would shrink the
  // queue another project asserts the length of.
  "labeling-dev",
  "labeling-ios",
  "labeling-android",
  // The review merge dialog (spec 2.8) resolves its one review, so it gets a
  // private org like every other mutating flow. Desktop-only — the dialog
  // opens from the decision panel, which the mobile projects do not render.
  "merge-dev",
  // Subscribing and removing both mutate the subscription list, so the webhook
  // page gets one org per device project for the same reason the registry does.
  "webhooks-dev",
  "webhooks-ios",
  "webhooks-android",
  // Minting and revoking both mutate the key list, so the API-keys page gets
  // one org per device project too.
  "keys-dev",
  "keys-ios",
  "keys-android",
  // A run started here ADVANCES, one task per poll of its ledger, so the run
  // rail has a real progression to follow (#1345). Starting one takes the
  // org's writer slot, so each device project gets its own.
  "watch-dev",
  "watch-ios",
  "watch-android",
  // The first results (#1350): a fresh tenant whose first run is still to
  // come, per device project and per retry (a first run happens once), and one
  // whose first run already landed.
  "first-dev-0",
  "first-dev-1",
  "first-dev-2",
  "first-ios-0",
  "first-ios-1",
  "first-ios-2",
  "first-android-0",
  "first-android-1",
  "first-android-2",
  "firstdone-dev",
  // The run morph (#1351): a run started here stays active while the journey
  // opens it, one org per device project.
  "morph-dev",
  "morph-ios",
  "morph-android",
  // The Connections page and the dataset Pipeline (#1608): registering,
  // retiring and binding connections all mutate the org, so each surface
  // gets one org per device project.
  "connections-dev",
  "connections-ios",
  "connections-android",
  "pipeline-dev",
  "pipeline-ios",
  "pipeline-android",
] as const;

export async function installTestFixtures(db: Db): Promise<void> {
  const passwordHash = await hashPassword(TEST_PASSWORD);
  const users = [
    {
      email: TEST_USERS.superAdmin,
      displayName: "Root Operator",
      isSuperAdmin: true,
      superAdminSource: "manual" as const,
    },
    { email: TEST_USERS.admin, displayName: "Ada Admin", isSuperAdmin: false },
    { email: TEST_USERS.steward, displayName: "Sam Steward", isSuperAdmin: false },
    { email: "password-only@acme.dev", displayName: "Password Only", isSuperAdmin: false },
    { email: TEST_USERS.viewer, displayName: "Vic Viewer", isSuperAdmin: false },
  ].map((user) => ({ ...user, id: ulid().toLowerCase(), passwordHash }));
  await db.insert(schema.users).values(users);

  await db
    .insert(schema.orgsRegistry)
    .values([
      { org: TEST_ORG, displayName: "Acme (dev)" },
      ...TRIAGE_ORGS.map((org) => ({ org, displayName: `Mutable (${org})` })),
    ]);

  const byEmail = new Map<string, string>(users.map((user) => [user.email, user.id]));
  const idOf = (email: string): string => {
    const id = byEmail.get(email);
    if (!id) throw new Error(`fixture user ${email} missing`);
    return id;
  };
  await db.insert(schema.orgMembers).values([
    { userId: idOf(TEST_USERS.admin), org: TEST_ORG, role: "admin" },
    { userId: idOf(TEST_USERS.steward), org: TEST_ORG, role: "steward" },
    { userId: idOf(TEST_USERS.viewer), org: TEST_ORG, role: "viewer" },
    ...TRIAGE_ORGS.flatMap((org) => [
      { userId: idOf(TEST_USERS.admin), org, role: "admin" as const },
      { userId: idOf(TEST_USERS.steward), org, role: "steward" as const },
    ]),
  ]);

  // An invite that has already expired (#1400): the first-sign-in router's
  // "your invite expired" page needs one, and an invite can only be created
  // live. Nobody can accept it, so every device project can read it at once.
  await db.insert(schema.invites).values({
    id: "fixture-expired-invite",
    org: TEST_ORG,
    email: "lapsed@acme.dev",
    role: "viewer",
    tokenHash: "fixture-expired-invite-has-no-usable-token",
    invitedBy: TEST_USERS.admin,
    expiresAt: new Date("2026-01-01T00:00:00Z"),
  });
  // A live invite nobody accepts: the accessibility sweep signs in through
  // Google as this address to reach /join's member view, and never presses Join.
  await db.insert(schema.invites).values({
    id: "fixture-a11y-invite",
    org: TEST_ORG,
    email: "a11y-join@acme.dev",
    role: "viewer",
    tokenHash: "fixture-a11y-invite-has-no-usable-token",
    invitedBy: TEST_USERS.admin,
    expiresAt: new Date("2099-01-01T00:00:00Z"),
  });

  const key = Buffer.from(env().ERWEB_CREDENTIAL_KEY, "base64");
  await db.insert(schema.orgCredentials).values(
    [TEST_ORG, ...TRIAGE_ORGS].flatMap((org) =>
      (["viewer", "steward", "admin"] as const).map((role) => {
        const sealed = seal(key, org, role, `erk_mock_${role}_secret_${org}`);
        return {
          org,
          role,
          keyId: `mock-${org}-${role}`,
          ciphertext: sealed.ciphertext,
          nonce: sealed.nonce,
        };
      }),
    ),
  );
}
