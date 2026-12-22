import { expect, test } from "@playwright/test";

/**
 * The public marketing surface.
 *
 * Every test here runs with **no session**, which is the property that matters:
 * this is the only part of the app a visitor sees before signing in, and the
 * proxy's default is to redirect everything to /login.
 *
 * Visual baselines are scoped to each section rather than `fullPage`. A long
 * landing page screenshotted whole would rewrite all three device baselines on
 * any change anywhere, and the diff would be thousands of pixels tall with no
 * indication of what moved. Per-section means a copy edit in the FAQ touches
 * the FAQ baseline only.
 *
 * Reminder for whoever regenerates them: `playwright.config.ts` sets
 * `ignoreSnapshots` off Linux, so a macOS run reports green having compared
 * nothing. Baselines come from `make frontend-baselines` or CI.
 */

test.describe("marketing", () => {
  test("a keyboard user can skip navigation and must agree to be contacted before sending", async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "Desktop keyboard traversal");
    await page.route("**/api/contact", (route) => route.fulfill({ json: { enabled: true } }));
    await page.goto("/contact");
    await page.keyboard.press("Tab");
    const skip = page.getByRole("link", { name: "Skip to main content" });
    await expect(skip).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByRole("main")).toBeFocused();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Sam");
    await page.getByRole("textbox", { name: "Work email" }).fill("sam@example.com");
    const consent = page.getByRole("checkbox", { name: /contacted about this enquiry/ });
    const send = page.getByRole("button", { name: "Send message" });
    await send.focus();
    await page.keyboard.press("Enter");
    await expect(consent).toBeFocused();
    await page.keyboard.press("Space");
    await expect(consent).toBeChecked();
    await page.keyboard.press("Tab");
    await expect(send).toBeFocused();
  });

  test("the landing page renders every section anonymously", async ({ page }) => {
    const response = await page.goto("/");
    expect(response?.status()).toBe(200);

    for (const section of [
      "marketing-header",
      "marketing-hero",
      "marketing-flow",
      "marketing-audit",
      "marketing-usage",
      "marketing-faq",
      "marketing-cta",
      "marketing-footer",
    ]) {
      await expect(page.getByTestId(section)).toBeVisible();
    }
  });

  test("every call to action points at the portal entry", async ({ page }) => {
    await page.goto("/");
    for (const cta of ["marketing-cta-header", "marketing-cta-closing"]) {
      await expect(page.getByTestId(cta)).toHaveAttribute("href", "/app");
    }
  });

  test("the header offers Login and Book a demo", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto("/");
    await expect(page.getByTestId("marketing-cta-header")).toHaveText("Login");
    await expect(page.getByTestId("marketing-cta-demo")).toHaveText("Book a demo");
    await expect(page.getByTestId("marketing-cta-demo")).toHaveAttribute("href", "/contact");
  });

  test("signed-out visitors can contact support and get a receipt", async ({ page }) => {
    const availability = await page.request.get("/api/contact");
    expect(availability.status()).toBe(200);
    await page.route("**/api/contact", async (route) => {
      if (route.request().method() === "GET") {
        await route.fulfill({ json: { enabled: true } });
        return;
      }
      const body = route.request().postDataJSON() as { id: string; topic: string };
      expect(body.topic).toBe("support");
      await route.fulfill({ status: 202, json: { receipt: body.id } });
    });
    await page.goto("/login");
    await page.getByRole("link", { name: "Contact support" }).click();
    await expect(
      page.getByRole("link", { name: "support@dupezero.com", exact: true }),
    ).toBeVisible();
    await expect(page.getByRole("combobox", { name: "Topic" })).toHaveValue("support");
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Sam");
    await page.getByRole("textbox", { name: "Work email" }).fill("sam@example.com");
    await page.getByRole("textbox", { name: "Message" }).fill("I need help with the API.");
    await page.getByRole("checkbox", { name: /contacted about this enquiry/ }).check();
    await page.getByRole("button", { name: "Send message" }).click();
    await expect(page.getByTestId("contact-status")).toContainText("We received your message.");
  });

  test("below 640px Login moves into the menu", async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 568 });
    await page.goto("/");
    await expect(page.getByTestId("marketing-cta-header")).toBeHidden();
    await expect(page.getByTestId("marketing-cta-demo")).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
    // The full DupeZero wordmark shows on phones, beside an icon-only Menu button.
    const logo = page.getByTestId("marketing-logo").locator("img:visible");
    await expect(logo).toHaveCount(1);
    await expect(logo).toHaveAttribute("src", /dupezero-logo-on-/);
    const logoBox = await logo.boundingBox();
    const menuBox = await page.getByTestId("marketing-menu-button").boundingBox();
    expect(logoBox && menuBox && logoBox.x + logoBox.width <= menuBox.x).toBe(true);
    await expect(page.getByRole("button", { name: "Menu" })).toBeVisible();
    await page.getByTestId("marketing-menu-button").click();
    await expect(page.getByTestId("marketing-menu-login")).toHaveAttribute("href", "/app");
  });

  test("the portal CTA sends a signed-out visitor to login and back", async ({ page }) => {
    // The header's Login button shows from 640px; below that it is in the menu.
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto("/");
    await page.getByTestId("marketing-cta-header").click();
    // The proxy's cookie gate catches /app before its database query runs, and
    // preserves the destination so login returns the visitor to it.
    await expect(page).toHaveURL(/\/login\?next=%2Fapp$/);
  });

  test("the FAQ opens without JavaScript state", async ({ page }) => {
    await page.goto("/");
    const first = page.getByTestId("marketing-faq").locator("details").first();
    await expect(first).not.toHaveAttribute("open", "");
    await first.locator("summary").click();
    await expect(first).toHaveAttribute("open", "");
  });

  test("the page carries Organization and WebSite JSON-LD", async ({ page }) => {
    await page.goto("/");
    const raw = await page.locator('script[type="application/ld+json"]').textContent();
    expect(raw).toBeTruthy();
    // The point of the assertion: React's handling of a <script> text child
    // leaves this parseable. If a React upgrade changes that, JSON-LD silently
    // stops working for every crawler and only this catches it.
    const parsed = JSON.parse(raw ?? "") as { "@graph": { "@type": string }[] };
    expect(parsed["@graph"].map((node) => node["@type"]).sort()).toEqual([
      "Organization",
      "WebSite",
    ]);
  });

  test("product and pricing carry SoftwareApplication; interior pages carry breadcrumbs", async ({
    page,
  }) => {
    for (const path of ["/product", "/pricing"]) {
      await page.goto(path);
      const blocks = await page.locator('script[type="application/ld+json"]').allTextContents();
      const types = blocks.map((b) => (JSON.parse(b) as { "@type": string })["@type"]);
      expect(types, path).toContain("SoftwareApplication");
      expect(types, path).toContain("BreadcrumbList");
      await expect(page.getByRole("navigation", { name: "Breadcrumb" })).toBeVisible();
    }
  });

  test("robots.txt is served as text and is not redirected", async ({ page }) => {
    const response = await page.goto("/robots.txt");
    expect(response?.status()).toBe(200);
    expect(response?.headers()["content-type"]).toContain("text/plain");
    const body = await response?.text();
    // The proxy's matcher excludes only .svg/.png/.ico/.webp, so without an
    // explicit PUBLIC_PATHS entry this would be a 307 to /login.
    expect(body).toContain("User-Agent: *");
    expect(body).toContain("Disallow: /app");
  });

  test("sitemap.xml is served as XML and lists only public paths", async ({ page }) => {
    const response = await page.goto("/sitemap.xml");
    expect(response?.status()).toBe(200);
    expect(response?.headers()["content-type"]).toContain("xml");
    const body = (await response?.text()) ?? "";
    expect(body).toContain("https://dupezero.com/");
    // Driven off MARKETING_PATHS, so the authenticated surface is excluded by
    // construction rather than by a disallow list someone has to maintain.
    for (const authenticated of ["/app", "/admin", "/login", "/dashboard"]) {
      expect(body).not.toContain(`https://dupezero.com${authenticated}`);
    }
  });

  test("the landing page carries the enforced security headers", async ({ page }) => {
    // security-headers.spec.ts deliberately checks a static page, a dynamic
    // page and an API route, because `headers()` can miss a serving path. `/`
    // changed category from dynamic to static in this change, so it is worth
    // one assertion of its own.
    const response = await page.goto("/");
    const headers = response?.headers() ?? {};
    expect(headers["x-content-type-options"]).toBe("nosniff");
    expect(headers["referrer-policy"]).toBeTruthy();
  });

  test("landing hero visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/");
    await expect(page.getByTestId("marketing-hero")).toBeVisible();
    await expect(
      page.getByTestId("pipeline-demo").getByRole("button", { name: "Still view of the pipeline" }),
    ).toBeDisabled();
    // Scrolling the whole hero into the mobile screenshot can place the sticky header over it.
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await expect(page.getByTestId("marketing-hero")).toHaveScreenshot("marketing-hero.png");
  });

  for (const stage of ["ingress", "dataset", "dedupe", "egress"]) {
    test(`landing ${stage} visual baseline @visual`, async ({ page }) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.goto("/");
      await page.addStyleTag({
        content: '[data-testid="marketing-header"] { visibility: hidden; }',
      });
      await expect(page.getByTestId(`trail-${stage}-panel`)).toHaveScreenshot(
        `marketing-${stage}.png`,
      );
    });
  }

  test("landing usage visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await expect(page.getByTestId("marketing-usage")).toHaveScreenshot("marketing-usage.png");
  });

  test("landing closing cta visual baseline @visual", async ({ page }) => {
    // Still, like the others: scrolling drives this section, so a moving one is
    // caught wherever the capture happened to scroll to.
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/");
    await expect(page.getByTestId("marketing-cta")).toBeVisible();
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await expect(page.getByTestId("marketing-cta")).toHaveScreenshot("marketing-cta.png");
  });
});
