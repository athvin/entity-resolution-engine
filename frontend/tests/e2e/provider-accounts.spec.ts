import { expect, test, type BrowserContext } from "@playwright/test";
import assert from "node:assert/strict";
import { createHash, randomBytes, randomUUID } from "node:crypto";
import postgres from "postgres";

import type { Identity } from "@/lib/auth/session";
import type { SignInMethods } from "@/lib/query/members";

import { chooseGoogleAccount, type GoogleAccount } from "./helpers";

const origin = "http://localhost:3200";

function fixtureDatabase() {
  const url = process.env.ERWEB_DATABASE_URL;
  assert(url, "the full-stack fixture must provide its PostgreSQL URL");
  return postgres(url, { max: 1 });
}

async function sessionFor(context: BrowserContext) {
  const response = await context.request.get("/api/auth/session");
  expect(response.status()).toBe(200);
  return (await response.json()) as Pick<Identity, "user" | "memberships">;
}

/** Follow a real provider redirect while the browser's cookie jar carries the attempt. */
async function google(context: BrowserContext, account: GoogleAccount, query = "") {
  await chooseGoogleAccount(context, account);
  const start = await context.request.get(`/api/auth/sso/google/start${query}`, {
    maxRedirects: 0,
  });
  expect(start.status()).toBe(302);
  const authorization = new URL(start.headers()["location"] ?? "");
  expect(authorization.searchParams.get("code_challenge_method")).toBe("S256");
  const chosen = await context.request.get(authorization.href, { maxRedirects: 0 });
  expect(chosen.status()).toBe(302);
  const callback = new URL(chosen.headers()["location"] ?? "");
  expect(callback.origin + callback.pathname).toBe(origin + "/api/auth/sso/google/callback");
  const result = await context.request.get(callback.href, { maxRedirects: 0 });
  expect(result.status()).toBe(303);
  expect((await context.cookies()).some((cookie) => cookie.name === "er_sso_google")).toBe(false);
  return result.headers()["location"];
}

test("a verified invite survives the callback and is accepted by the Rust join operation", async ({
  context,
  page,
}) => {
  const db = fixtureDatabase();
  const email = randomUUID() + "@example.test";
  const account = { sub: randomUUID(), email, name: "Invited Member" };
  const invite = randomBytes(32).toString("base64url");
  const id = randomUUID();
  try {
    await db`insert into erweb.invites(id,org,email,role,token_hash,invited_by,expires_at)
      values (${id},'acme-dev',${email},'viewer',${createHash("sha256").update(invite).digest("hex")},'fixture',now()+interval '1 day')`;
    expect(await google(context, account, "?invite=" + invite)).toBe("/join");
    const cookies = await context.cookies();
    expect(cookies.find((cookie) => cookie.name === "er_pending_identity")).toMatchObject({
      httpOnly: true,
      path: "/",
    });
    expect(cookies.some((cookie) => cookie.name === "er_session")).toBe(false);
    const pending = await db`select id from erweb.users where email=${email}`;
    expect(pending).toHaveLength(0);
    await page.goto("/join");
    await expect(page.getByTestId("join-summary")).toContainText("as viewer");
    await page.getByTestId("join-submit").click();
    await expect(page).toHaveURL(/\/acme-dev(?:\/|$)/);
    const session = await sessionFor(context);
    expect(session.user.email).toBe(email);
    expect(session.memberships).toContainEqual({ org: "acme-dev", role: "viewer" });
    expect(await google(context, account, "?next=%2Facme-dev%2Fsettings%2Fprofile")).toBe(
      "/acme-dev/settings/profile",
    );
    const events = await db<
      { action: string }[]
    >`select a.action from erweb.audit a join erweb.users u on u.id=a.user_id where u.email=${email}`;
    expect(events.map((row) => row.action)).toContain("auth.login");
    const [acceptance] =
      await db`select a.acting_org,a.impersonating,s.user_id=a.user_id as same_actor
      from erweb.audit a join erweb.sessions s on s.id=a.session_id
      where a.user_id=${session.user.id} and a.action='auth.join'`;
    expect(acceptance).toMatchObject({
      acting_org: "acme-dev",
      impersonating: false,
      same_actor: true,
    });
  } finally {
    await db.end();
  }
});

test("a verified member can accept multiple pending workspaces while a link only shows its own offer", async ({
  context,
  page,
}) => {
  const db = fixtureDatabase();
  const email = randomUUID() + "@example.test";
  const account = { sub: randomUUID(), email };
  const secondOrg = `second-${randomUUID().slice(0, 8)}`;
  const [first, second, expired] = [randomUUID(), randomUUID(), randomUUID()];
  const link = randomBytes(32).toString("base64url");
  const digest = createHash("sha256").update(link).digest("hex");
  try {
    await db`insert into erweb.invites(id,org,email,role,token_hash,invited_by,expires_at)
      values (${first},'acme-dev',${email},'viewer',${digest},'fixture',now()+interval '1 day'),
      (${second},${secondOrg},${email},'steward',${randomUUID()},'fixture',now()+interval '1 day'),
      (${expired},'expired-fixture',${email},'admin',${randomUUID()},'fixture',now()-interval '1 day')`;
    expect(await google(context, account, "?invite=" + link)).toBe("/join");
    await page.goto("/join");
    await expect(page.getByTestId("join-summary")).toContainText("as viewer");
    await expect(page.getByText(secondOrg, { exact: false })).toHaveCount(0);

    expect(await google(context, account)).toBe("/join");
    await page.goto("/join");
    await expect(page.getByRole("checkbox")).toHaveCount(2);
    await expect(page.getByRole("checkbox", { name: /as viewer/ })).toBeChecked();
    await expect(page.getByRole("checkbox", { name: /as steward/ })).toBeChecked();
    await page.getByTestId("join-submit").click();
    await expect(page).toHaveURL(/\/acme-dev(?:\/|$)/);
    const session = await sessionFor(context);
    expect(session.memberships).toEqual([
      { org: "acme-dev", role: "viewer" },
      { org: secondOrg, role: "steward" },
    ]);
    const offers =
      await db`select id,accepted_at is not null as used from erweb.invites where email=${email}`;
    expect(offers).toEqual(
      expect.arrayContaining([
        { id: first, used: true },
        { id: second, used: true },
        { id: expired, used: false },
      ]),
    );
    const tours =
      await db`select org from erweb.user_onboarding where user_id=${session.user.id} and tour_kind='member' order by org`;
    expect(tours).toEqual([{ org: "acme-dev" }, { org: secondOrg }]);
  } finally {
    await db.end();
  }
});

test("a staff domain grant expires after twelve hours and is rechecked on the next sign-in", async ({
  context,
  browser,
}) => {
  const db = fixtureDatabase();
  const sub = randomUUID(),
    email = randomUUID() + "@dupezero.com";
  const person = { sub, email, hd: "dupezero.com", name: "Fixture Staff" };
  const second = await browser.newContext({ baseURL: origin });
  try {
    expect(await google(context, person)).toBe("/admin");
    const sessionCookie = (await context.cookies()).find((cookie) => cookie.name === "er_session");
    expect(sessionCookie).toMatchObject({ httpOnly: true });
    const staff = await sessionFor(context);
    expect(staff.user).toMatchObject({
      email,
      isSuperAdmin: true,
      superAdminSource: "google_domain",
    });
    const [row] =
      await db`select s.absolute_expiry,extract(epoch from s.expires_at-s.created_at)::int as duration
      from erweb.sessions s join erweb.users u on u.id=s.user_id where u.email=${email}`;
    assert(row);
    expect(row.absolute_expiry).toBe(true);
    expect(Math.abs(Number(row.duration) - 43200)).toBeLessThanOrEqual(2);
    expect(await google(second, { sub, email: randomUUID() + "@example.test" })).toBe(
      "/login?error=no-workspace",
    );
    expect((await context.request.get("/api/auth/session")).status()).toBe(401);
    const changed = await sessionFor(second);
    expect(changed.user).toMatchObject({ email, isSuperAdmin: false, superAdminSource: null });
    const events = await db<
      { action: string }[]
    >`select a.action from erweb.audit a join erweb.users u on u.id=a.user_id where u.email=${email} and a.acting_role='system' order by a.at`;
    expect(events.map((row) => row.action)).toEqual([
      "user.super_admin.granted",
      "user.super_admin.revoked",
    ]);
  } finally {
    await second.close();
    await db.end();
  }
});

test("a password account links a chosen provider in Profile and retains password access after removal", async ({
  context,
}) => {
  const db = fixtureDatabase();
  const user = randomUUID(),
    email = randomUUID() + "@example.test";
  const account = { sub: randomUUID(), email, name: "Linked Account" };
  const password = () =>
    context.request.post("/api/auth/login", {
      headers: { Origin: origin },
      data: { email, password: "password-123!" },
    });
  try {
    await db`insert into erweb.users(id,email,display_name,password_hash)
      select ${user},${email},'Linked Account',password_hash from erweb.users where email='admin@acme.dev'`;
    expect(await google(context, account)).toBe("/login?error=sso_password_account");
    expect((await password()).status()).toBe(200);
    expect(await google(context, account, "?intent=link&next=%2F")).toBe("/?google=linked");
    const listed = (await (
      await context.request.get("/api/auth/identities")
    ).json()) as SignInMethods;
    expect(listed).toMatchObject({
      google_available: true,
      has_password: true,
      identities: [{ provider: "google", email_at_link: email }],
    });
    const [linked] = listed.identities;
    assert(linked);
    await context.clearCookies();
    expect(await google(context, account)).toBe("/login?error=no-workspace");
    const removed = await context.request.delete("/api/auth/identities", {
      headers: { Origin: origin },
      data: { id: linked.id },
    });
    expect(await removed.json()).toEqual({ unlinked: true });
    const audits = await db`select a.action, s.user_id=a.user_id as same_account from erweb.audit a
      join erweb.sessions s on s.id=a.session_id where a.user_id=${user} and a.action like 'auth.identity.%' order by a.at`;
    expect(audits).toEqual([
      { action: "auth.identity.link", same_account: true },
      { action: "auth.identity.unlink", same_account: true },
    ]);
    await context.clearCookies();
    expect((await password()).status()).toBe(200);
    await db`update erweb.users set disabled_at=now() where id=${user}`;
    expect((await context.request.get("/api/auth/session")).status()).toBe(401);
  } finally {
    await db.end();
  }
});
