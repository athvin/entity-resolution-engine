import { mkdirSync } from "node:fs";
import path from "node:path";
import { expect, type BrowserContext, type Page } from "@playwright/test";

/** Every org lands with one dataset named `default`; the tier works inside it. */
export const DS = "default";

const walkthroughDir = path.join(
  process.env.PLAYWRIGHT_ARTIFACTS_DIR ?? path.join(process.cwd(), "tests/e2e/__artifacts__"),
  "walkthrough",
);

let step = 0;

/**
 * Save a numbered full-page screenshot of the current journey step. These are
 * the visual record that end-to-end functionality actually works — uploaded as
 * artifacts, never pixel-compared (live data means live pixels).
 */
export async function snap(page: Page, name: string): Promise<void> {
  mkdirSync(walkthroughDir, { recursive: true });
  step += 1;
  const prefix = String(step).padStart(2, "0");
  const project = page.context().browser()?.browserType().name() ?? "browser";
  await page.screenshot({
    path: path.join(walkthroughDir, `${prefix}-${name}-${project}.png`),
    fullPage: true,
  });
}

/** Who the mock IdP's account chooser picks (tests/mock-erserver/oidc.mjs). */
export interface GoogleAccount {
  sub: string;
  email: string;
  name?: string;
}

/**
 * Choose the Google account for this browser context (#1399, #1619): the mock
 * IdP (served on this tier by `mock-idp.mjs`) reads a `mock_oidc` cookie on
 * localhost. The same mechanism as the functional tier's helper of the same
 * name, which is not imported because that module carries that tier's fixtures.
 */
export async function chooseGoogleAccount(
  context: BrowserContext,
  account: GoogleAccount,
): Promise<void> {
  await context.clearCookies({ name: "mock_oidc" });
  await context.addCookies([
    {
      name: "mock_oidc",
      value: Buffer.from(JSON.stringify(account)).toString("base64url"),
      domain: "localhost",
      path: "/",
    },
  ]);
}

/**
 * Open the login door's password form. Since the front door (#1403) the page
 * leads with Google and the password form is one press away; every seeded
 * persona signs in with a password, so every journey opens it first. The
 * functional tier's helper of the same name (tests/functional/helpers.ts).
 */
export async function openPasswordForm(page: Page): Promise<void> {
  await page.getByTestId("login-password-toggle").click();
  await expect(page.getByLabel("Email")).toBeVisible();
}
