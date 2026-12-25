import { expect, type BrowserContext, type Page, type Request } from "@playwright/test";

/** macOS WebKit uses Option-Tab to include links and buttons in keyboard navigation. */
export function nextControlKey(page: Page): string {
  const browser = page.context().browser()?.browserType().name();
  return browser === "webkit" && process.platform === "darwin" ? "Alt+Tab" : "Tab";
}

/** Fixture identities installed by ERWEB_TEST_FIXTURES=1 (see src/lib/db/test-fixtures.ts). */
export const USERS = {
  superAdmin: "root@er.dev",
  admin: "admin@acme.dev",
  steward: "steward@acme.dev",
  viewer: "viewer@acme.dev",
} as const;

export const PASSWORD = "password-123!";
export const ORG = "acme-dev";

/** The dataset every journey runs inside: the mock mirrors the backend sweep,
 * so each fixture org carries exactly one dataset named `default`. */
export const DS = "default";

/** Reserved for tests that mutate mock state; never pixel-compared. */
export const ORG_MUTABLE = "mutable-dev";

/** One private triage org per device project, so parallel projects never race. */
export function triageOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "mutable-dev",
    "mobile-safari": "mutable-ios",
    "mobile-chrome": "mutable-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no triage org for project ${projectName}`);
  return org;
}

/** The wizard journey's own org per project: its activate path PUBLISHES a
 * sources change, which would flip the shared triage org's active config out
 * from under the config-studio tier assertions. */
export function wizardOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "wizard-dev",
    "mobile-safari": "wizard-ios",
    "mobile-chrome": "wizard-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no wizard org for project ${projectName}`);
  return org;
}

/** The run rail's org per project (#1345): a run started there advances one
 * task per poll of its ledger, and starting one takes the org's writer slot. */
/**
 * A fresh tenant whose first full run is still to come (#1350): its dashboard
 * is the onboarding checklist with the run armed. One per device project and
 * per retry, because a first run happens once.
 */
export function firstRunOrg(projectName: string, retry: number): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "dev",
    "mobile-safari": "ios",
    "mobile-chrome": "android",
  };
  const device = byProject[projectName];
  if (!device) throw new Error(`no first-run org for project ${projectName}`);
  return `first-${device}-${String(Math.min(retry, 2))}`;
}

/** Where the run morph's journey starts its runs (#1351): they stay queued. */
export function morphOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "morph-dev",
    "mobile-safari": "morph-ios",
    "mobile-chrome": "morph-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no morph org for project ${projectName}`);
  return org;
}

export function watchOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "watch-dev",
    "mobile-safari": "watch-ios",
    "mobile-chrome": "watch-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no watch org for project ${projectName}`);
  return org;
}

/** The finished run each watch org starts with, at a fixed id. */
export const WATCH_DONE_JOB = "01jmwatchd0ne0000000000001";

/** The registry's own org per project: activating a version ARCHIVES the one it
 * replaces, so a project that activates would otherwise flip the state another
 * project is asserting about — all three projects share one mock server. */
export function modelOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "models-dev",
    "mobile-safari": "models-ios",
    "mobile-chrome": "models-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no models org for project ${projectName}`);
  return org;
}

/** Tagging's own org per project: creating a tag changes the vocabulary every
 * other test on that org is offered, and all three projects share one mock
 * server. Same reason the registry, webhooks and labelling each get three. */
export function tagOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "tags-dev",
    "mobile-safari": "tags-ios",
    "mobile-chrome": "tags-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no tag org for project ${projectName}`);
  return org;
}

/** Labelling's own org per project: recording a verdict REMOVES the pair from
 * the queue (the server excludes already-labelled pairs), so a project that
 * labels would shrink the queue another project is asserting the length of. */
export function labelingOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "labeling-dev",
    "mobile-safari": "labeling-ios",
    "mobile-chrome": "labeling-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no labelling org for project ${projectName}`);
  return org;
}

/** The multi-dataset org per project: the manage screen creates, suspends and
 * resumes datasets, and all three projects share one mock server, so a
 * project that suspends would freeze a dataset another is asserting is live. */
export function datasetsOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "datasets-dev",
    "mobile-safari": "datasets-ios",
    "mobile-chrome": "datasets-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no datasets org for project ${projectName}`);
  return org;
}

/** The webhook page's own org per project: subscribing and removing both
 * mutate the list, and all three projects share one mock server, so a project
 * that removes would delete the row another is asserting about. */
export function webhookOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "webhooks-dev",
    "mobile-safari": "webhooks-ios",
    "mobile-chrome": "webhooks-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no webhooks org for project ${projectName}`);
  return org;
}

/** The Connections page's own org per project (#1608): registering, testing
 * and retiring a connection each mutate the org's list. */
export function connectionsOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "connections-dev",
    "mobile-safari": "connections-ios",
    "mobile-chrome": "connections-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no connections org for project ${projectName}`);
  return org;
}

/** The Pipeline's own org per project (#1608): two mapped sources and three
 * connections, and every binding an admin attaches mutates the pipeline. */
export function pipelineOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "pipeline-dev",
    "mobile-safari": "pipeline-ios",
    "mobile-chrome": "pipeline-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no pipeline org for project ${projectName}`);
  return org;
}

/**
 * Open the email-and-password form on /login. The functional tier runs with
 * Google sign-in on, so /login is the front door (#1403): "Continue with
 * Google" first, the password form behind a "Use email and password"
 * disclosure. A spec that drives that form through the UI opens it first.
 */
export async function openPasswordForm(page: Page): Promise<void> {
  await page.getByTestId("login-password-toggle").click();
  await expect(page.getByLabel("Email")).toBeVisible();
}

/** Sign in through the real BFF; page.request shares the page's cookie jar. */
export async function login(page: Page, email: string): Promise<void> {
  const response = await page.request.post("/api/auth/login", {
    data: { email, password: PASSWORD },
  });
  if (!response.ok()) {
    throw new Error(`login as ${email} failed: ${String(response.status())}`);
  }
}

/**
 * Fill a CONTROLLED input across the hydration boundary.
 *
 * A fill that lands BEFORE React hydrates deadlocks the input on React 19,
 * and retrying the same fill cannot escape it. Mechanism, reconstructed from
 * the workers=2 campaign traces (grow.spec's assistant test, mobile-safari —
 * the one engine slow enough to lose the race under CPU contention):
 *
 *  1. `fill(text)` pre-hydration: the text sits in the DOM, no listener yet.
 *  2. Hydration completes. React 19 PRESERVES user-entered DOM text rather
 *     than wiping it to the rendered value — and primes its internal value
 *     tracker with that DOM text, while component state stays "".
 *  3. Every later `fill(text)` sets the SAME string, so the tracker sees no
 *     change, no `onChange` fires, state stays empty, and a submit gated on
 *     it (`disabled={!input.trim()}`) never enables. The trace shows exactly
 *     this terminal state: text visible in the input, button disabled, page
 *     JS demonstrably alive (route prefetches, session fetch).
 *
 * The clear-then-fill pair breaks the deadlock: the "" -> text transition
 * always differs from the tracker, so once hydration has happened one retry
 * fires `onChange` and the gated control enables — which is the condition
 * only reachable through React state, hence the inner assertion.
 */
export async function hydratedFill(
  page: Page,
  inputTestId: string,
  text: string,
  enablesTestId: string,
): Promise<void> {
  await expect(async () => {
    const box = page.getByTestId(inputTestId);
    await box.fill("");
    await box.fill(text);
    await expect(page.getByTestId(enablesTestId)).toBeEnabled({ timeout: 500 });
  }).toPass({ timeout: 15_000 });
}

/** The API-keys page's own org per project: minting and revoking both mutate
 * the list, and all three projects share one mock server. */
export function apiKeyOrg(projectName: string): string {
  const byProject: Record<string, string> = {
    "desktop-chromium": "keys-dev",
    "mobile-safari": "keys-ios",
    "mobile-chrome": "keys-android",
  };
  const org = byProject[projectName];
  if (!org) throw new Error(`no api-keys org for project ${projectName}`);
  return org;
}

/**
 * Wait until the page renders frames on time again: `count` consecutive
 * animation frames each under `budgetMs`.
 *
 * Use this before an element screenshot on a large page. `goto` resolves at
 * `load`, but hydrating a big client tree (the ~6k-element /docs reference)
 * can then block WebKit's main thread for well over a second. Playwright's
 * screenshot waits for fonts and for two stable frames, so it would spend
 * its whole timeout queued behind that block (#1281). This waits only for
 * the page to be ready; it changes nothing the screenshot asserts.
 */
export async function framesSettled(page: Page, count = 10, budgetMs = 50): Promise<void> {
  await page.evaluate(
    ([needed, budget]) =>
      new Promise<void>((resolve) => {
        let last = performance.now();
        let streak = 0;
        const tick = (now: number) => {
          streak = now - last < budget ? streak + 1 : 0;
          last = now;
          if (streak >= needed) resolve();
          else requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
      }),
    [count, budgetMs] as const,
  );
}

/**
 * Assert the marketing header marks `label` as the current page, opening the
 * phone menu first when the header has one. Call it after a header link click.
 *
 * The URL changes before the new page commits, and `MarketingNav` closes the
 * menu on that commit, so a menu opened in between is shut again. Under next
 * 16.5 the window is wide enough to hit every time: the trace of the failure
 * shows the reopen click landing while a view transition still showed the old
 * page. Waiting for `aria-expanded="false"` does not close it, because the
 * link's `onNavigate` already shut the menu at the click. So retry the open
 * until the mark is there: the mark comes from that same commit, so this
 * cannot pass early, and a close on the commit just costs one more try.
 */
export async function expectCurrentInMainNav(page: Page, label: string): Promise<void> {
  const menu = page.getByTestId("marketing-menu-button");
  const link = page
    .getByRole("navigation", { name: "Main navigation" })
    .getByRole("link", { name: label, exact: true });
  if (!(await menu.isVisible())) {
    await expect(link).toHaveAttribute("aria-current", "page");
    return;
  }
  await expect(async () => {
    if ((await menu.getAttribute("aria-expanded")) !== "true") await menu.click();
    await expect(link).toHaveAttribute("aria-current", "page", { timeout: 1_000 });
  }).toPass();
}

/**
 * The review inbox's record-pair reads in flight (#1357): the field grid's own
 * fetch and the prefetch of the cursor's neighbours. Start it BEFORE the page
 * loads; a request it never saw start is one it cannot see finish.
 *
 * `settled` waits for every one of them to land, which is the pause a person
 * leaves between two key presses. A guard that presses keys faster than any
 * prefetch could answer would be testing the network, not the inbox.
 */
export function trackRecordPairReads(page: Page): { settled: () => Promise<void> } {
  const pending = new Set<Request>();
  const done = (request: Request) => {
    pending.delete(request);
  };
  page.on("request", (request) => {
    if (request.url().includes("/records?key=")) pending.add(request);
  });
  page.on("requestfinished", done);
  page.on("requestfailed", done);
  return {
    settled: async () => {
      await expect.poll(() => pending.size).toBe(0);
    },
  };
}

/** Who the mock IdP's account chooser picks (tests/mock-erserver/oidc.mjs), plus
 * the tamper knobs its negative cases use. */
export interface ChosenAccount {
  sub?: string;
  email?: string;
  email_verified?: boolean;
  hd?: string;
  name?: string;
  aud?: string;
  nonce?: string;
  exp_offset?: number;
  state?: string;
}

/**
 * Choose the Google account for this browser context (#1399): the mock reads a
 * `mock_oidc` cookie on localhost. Per context, because the device projects
 * share one mock server. `null` is the person cancelling at the chooser.
 */
export async function chooseGoogleAccount(
  context: BrowserContext,
  account: ChosenAccount | null,
): Promise<void> {
  await context.clearCookies({ name: "mock_oidc" });
  if (account === null) return;
  await context.addCookies([
    {
      name: "mock_oidc",
      value: Buffer.from(JSON.stringify(account)).toString("base64url"),
      domain: "localhost",
      path: "/",
    },
  ]);
}
