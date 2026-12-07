import { createHash, randomBytes, randomUUID } from "node:crypto";
import { EventEmitter } from "node:events";
import { Readable } from "node:stream";
import { eq } from "drizzle-orm";
import { beforeAll, beforeEach, expect, it, vi } from "vitest";

const { sts } = vi.hoisted(() => ({ sts: vi.fn() }));
vi.mock("next/headers", () => ({ headers: () => Promise.resolve(new Headers()) }));
vi.mock("node:https", () => ({ default: { get: sts } }));
vi.mock("@/lib/bff/admin", () => ({
  requireSuperAdmin: vi.fn().mockResolvedValue({ userId: "test-operator" }),
  operatorFetch: vi.fn().mockResolvedValue([]),
}));
const account = "123456789012";
const role = "AWSReservedSSO_ProdAdmin_0123456789abcdef";
const roleArn = `arn:aws:iam::${account}:role/aws-reserved/sso.amazonaws.com/us-east-2/${role}`;
const actor = `arn:aws:sts::${account}:assumed-role/${role}/test-operator`;
const stsRequest = randomUUID();

process.env.ERWEB_DATABASE_URL = "pglite://memory";
process.env.ERWEB_SESSION_SECRET = "demo-invite-test-secret-0123456789";
process.env.ERWEB_CREDENTIAL_KEY = Buffer.alloc(32).toString("base64");
process.env.ERSERVER_OPERATOR_TOKEN = "test";
process.env.ERWEB_PUBLIC_BASE_URL = "https://dupezero.com";
process.env.ERWEB_DEMO_INVITE_ROLE_ARN = roleArn;
delete process.env.ERWEB_TEST_FIXTURES;

const { db, schema } = await import("@/lib/db");
const { env } = await import("@/lib/env");
const { acceptInvite, createInvite, readInvite, hashToken } = await import("@/lib/bff/members");
const { issueApprovedDemoInvite } = await import("@/lib/bff/demo-invite");
const email = "invited@example.test";
const token = randomBytes(32).toString("base64url");
const prepare = { action: "prepare", email, invite_sha256: hashToken(token) };

function post(body: object) {
  return issueApprovedDemoInvite(
    new Request("https://dupezero.com/api/demo-invite", {
      method: "POST",
      body: JSON.stringify(body),
    }),
  );
}
function proofFor(
  challenge: string,
  changes: Record<string, string> = {},
  host = "sts.us-east-2.amazonaws.com",
) {
  const params = new URLSearchParams({
    Action: "GetCallerIdentity",
    Version: "2011-06-15",
    "X-Amz-Algorithm": "AWS4-HMAC-SHA256",
    "X-Amz-Credential": "test",
    "X-Amz-Date": "test",
    "X-Amz-Expires": "60",
    "X-Amz-Security-Token": "synthetic",
    "X-Amz-SignedHeaders": "host;x-k8s-aws-id",
    "X-Amz-Signature": createHash("sha256").update(challenge).digest("hex"),
    ...changes,
  });
  return "k8s-aws-v1." + Buffer.from(`https://${host}/?${params}`).toString("base64url");
}
async function approval() {
  const prepared = await post(prepare);
  if (!("challenge" in prepared)) throw new Error("missing challenge");
  return { action: "issue", challenge: prepared.challenge, proof: proofFor(prepared.challenge) };
}
function mockSts(arn = actor, status = 200, accountId = account) {
  sts.mockImplementation(
    (
      opts: { hostname: string; path: string; headers: Record<string, string> },
      receive: (reply: Readable) => void,
    ) => {
      expect(opts.hostname).toBe("sts.us-east-2.amazonaws.com");
      const digest = new URLSearchParams(opts.path.slice(2)).get("X-Amz-Signature");
      const valid =
        digest !== null && opts.headers["x-k8s-aws-id"] === "dupezero-demo-invite-" + digest;
      const response = Readable.from([
        Buffer.from(
          JSON.stringify({
            GetCallerIdentityResponse: {
              GetCallerIdentityResult: { Arn: arn, Account: accountId },
              ResponseMetadata: { RequestId: stsRequest },
            },
          }),
        ),
      ]);
      receive(Object.assign(response, { statusCode: valid ? status : 403 }));
      return new EventEmitter();
    },
  );
}
beforeAll(async () => {
  await db();
});
beforeEach(async () => {
  const database = await db();
  await database.delete(schema.orgMembers);
  await database.delete(schema.invites);
  await database.delete(schema.audit);
  await database.delete(schema.users);
  await database.delete(schema.orgsRegistry);
  await database.insert(schema.orgsRegistry).values({ org: "demo-login", displayName: "Demo" });
  sts.mockReset();
  mockSts();
});

it("enables issuance only for the configured production deployment", async () => {
  const settings = env();
  settings.ERWEB_DEMO_INVITE_ROLE_ARN = undefined;
  try {
    await expect(post(prepare)).rejects.toMatchObject({ status: 404 });
  } finally {
    settings.ERWEB_DEMO_INVITE_ROLE_ARN = roleArn;
  }
  expect(sts).not.toHaveBeenCalled();
});
it("contacts only the fixed STS method and requires a signed challenge header", async () => {
  const valid = await approval();
  for (const proof of [
    proofFor(valid.challenge, {}, "other.example"),
    proofFor(valid.challenge, { Action: "Other" }),
    proofFor(valid.challenge, { "X-Amz-SignedHeaders": "host" }),
    proofFor(valid.challenge, { action: "GetCallerIdentity" }),
  ]) {
    await expect(post({ ...valid, proof })).rejects.toMatchObject({ status: 404 });
  }
  expect(sts).not.toHaveBeenCalled();
  await expect(post({ ...valid, proof: proofFor("other challenge") })).rejects.toMatchObject({
    status: 404,
  });
  for (const arn of [
    actor.replace("ProdAdmin", "PlatformAdmin"),
    actor.replace(role, role.slice(0, -1) + "0"),
    actor.replace(account, "111111111111"),
  ]) {
    mockSts(arn);
    await expect(post(valid)).rejects.toMatchObject({ status: 404 });
  }
  mockSts(actor, 503);
  await expect(post(valid)).rejects.toMatchObject({ status: 503 });
  expect(await (await db()).select().from(schema.invites)).toHaveLength(0);
});

it("rejects other scopes, another signer, tampering, and expired challenges", async () => {
  await expect(post({ ...prepare, role: "super_admin", org: "another" })).rejects.toMatchObject({
    status: 422,
  });
  const valid = await approval();
  await expect(post({ ...valid, challenge: valid.challenge.slice(1) })).rejects.toMatchObject({
    status: 404,
  });
  await expect(post({ ...valid, email: "second@example.test" })).rejects.toMatchObject({
    status: 422,
  });
  vi.useFakeTimers({ toFake: ["Date"] });
  try {
    vi.setSystemTime(new Date(Date.now() + 301_000));
    await expect(post(valid)).rejects.toMatchObject({ status: 404 });
  } finally {
    vi.useRealTimers();
  }
  expect(await (await db()).select().from(schema.audit)).toHaveLength(0);
});

it("creates one pending admin invite, audits retries once and accepts only once", async () => {
  const valid = await approval();
  const first = await post(valid);
  expect(await post(valid)).toEqual(first);
  const database = await db();
  expect(await database.select().from(schema.users)).toHaveLength(0);
  expect(await database.select().from(schema.orgMembers)).toHaveLength(0);
  expect(await database.select().from(schema.audit)).toMatchObject([
    { userId: actor, detail: { sts_request_id: stsRequest } },
  ]);
  expect(await readInvite(token)).toMatchObject({
    org: "demo-login",
    email,
    role: "admin",
    needs_account: true,
  });
  await expect(readInvite(valid.challenge)).rejects.toMatchObject({ status: 404 });
  const results = await Promise.allSettled(
    [1, 2].map(() =>
      acceptInvite(token, "test-password-long", null, () => Promise.resolve("test-hash")),
    ),
  );
  expect(results.filter((r) => r.status === "fulfilled")).toHaveLength(1);
  expect(await database.select().from(schema.orgMembers)).toMatchObject([
    { org: "demo-login", role: "admin" },
  ]);
  expect(await database.select().from(schema.users)).toMatchObject([
    { email, isSuperAdmin: false },
  ]);
  await expect(post(valid)).rejects.toMatchObject({ status: 409 });
});

it("orders invitation receipts alongside other audit events by time", async () => {
  await post(await approval());
  const database = await db();
  await database.insert(schema.audit).values({
    id: "01newer",
    at: new Date(Date.now() + 1000),
    userId: "test",
    actingRole: "operator",
    action: "test",
  });
  const { GET } = await import("@/app/api/admin/audit/route");
  const response = await GET(new Request("https://dupezero.com/api/admin/audit"));
  expect(await response.json()).toMatchObject({
    app: [{ id: "01newer" }, { action: "member.invite" }],
  });
});

it("requires existing-account sign-in and refuses to restore a superseded invitation", async () => {
  const database = await db();
  await database
    .insert(schema.users)
    .values({ id: "existing", email, displayName: "Existing", passwordHash: "unchanged" });
  const valid = await approval();
  await post(valid);
  await expect(
    acceptInvite(token, "replacement-password", null, () => Promise.resolve("changed")),
  ).rejects.toMatchObject({ status: 403 });
  expect(
    await database.select().from(schema.users).where(eq(schema.users.id, "existing")),
  ).toMatchObject([{ passwordHash: "unchanged" }]);
  const newer = await createInvite("demo-login", email, "viewer", "workspace admin");
  await expect(post(valid)).rejects.toMatchObject({ status: 409 });
  await expect(readInvite(token)).rejects.toMatchObject({ status: 404 });
  expect(await readInvite(newer.token)).toMatchObject({ role: "viewer" });
});

it("rolls back if the workspace is missing or the recipient is already a member", async () => {
  const database = await db();
  const valid = await approval();
  await database.delete(schema.orgsRegistry);
  await expect(post(valid)).rejects.toMatchObject({ status: 409 });
  await database.insert(schema.orgsRegistry).values({ org: "demo-login", displayName: "Demo" });
  await database.insert(schema.users).values({ id: "member", email, displayName: "Member" });
  await database
    .insert(schema.orgMembers)
    .values({ org: "demo-login", userId: "member", role: "viewer" });
  await expect(post(valid)).rejects.toMatchObject({ status: 409 });
  expect(await database.select().from(schema.audit)).toHaveLength(0);
  expect(await database.select().from(schema.orgMembers)).toMatchObject([{ role: "viewer" }]);
});
