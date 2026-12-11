import { expect, test } from "@playwright/test";

import { FOOTER_COLUMNS, HEADER_LINKS } from "../../src/components/marketing/site-links";
import { MARKETING_PATHS, MARKETING_UNLISTED_PATHS } from "../../src/lib/site/routes";

/**
 * The content pages: each renders anonymously, is reachable from the header,
 * and keeps the indexed/unlisted split the sitemap depends on. Runs on every
 * project, so the small-screen Menu path is covered on the phone projects.
 */
test.describe("marketing content pages", () => {
  for (const path of [...MARKETING_PATHS, ...MARKETING_UNLISTED_PATHS]) {
    test(`${path} renders anonymously with one h1`, async ({ page }) => {
      const response = await page.goto(path);
      expect(response?.status()).toBe(200);
      await expect(page.getByRole("heading", { level: 1 })).toHaveCount(1);
      await expect(page).toHaveTitle(/\S/);
      await expect(page.locator('link[rel="canonical"]')).toHaveJSProperty(
        "href",
        `https://dupezero.com${path}`,
      );
      await expect(page.locator('meta[property="og:image"]')).toHaveAttribute(
        "content",
        "https://dupezero.com/opengraph-image.png",
      );
      await expect(page.locator('meta[name="twitter:image:alt"]')).toHaveAttribute("content", /\S/);
      await expect(page.locator("img:not([alt])")).toHaveCount(0);
      const robots = page.locator('meta[name="robots"]');
      if (MARKETING_UNLISTED_PATHS.includes(path)) {
        await expect(robots).toHaveAttribute("content", /noindex/);
      } else {
        await expect(robots).toHaveCount(0);
      }
    });
  }

  test("every header link navigates and is marked current", async ({ page }) => {
    for (const { href, label } of HEADER_LINKS.filter((l) => !l.groups)) {
      await page.goto("/");
      const menu = page.getByTestId("marketing-menu-button");
      if (await menu.isVisible()) await menu.click();
      const nav = page.getByRole("navigation", { name: "Main navigation" });
      await nav.getByRole("link", { name: label, exact: true }).click();
      await expect(page).toHaveURL(new RegExp(`${href}$`));
      // The URL can change before the new page commits, and the menu closes
      // on that commit. Reopening it any earlier toggles the still-open menu
      // shut, and the commit then leaves it closed: reproduced by delaying the
      // route's payload, and seen once under the full tier's load. Wait for
      // the close, which is proof the new page is in.
      if (await menu.isVisible()) {
        await expect(menu).toHaveAttribute("aria-expanded", "false");
        await menu.click();
      }
      await expect(nav.getByRole("link", { name: label, exact: true })).toHaveAttribute(
        "aria-current",
        "page",
      );
    }
  });

  test("the old How it works URL lands on the Product page's walkthrough", async ({ page }) => {
    const response = await page.request.get("/how-it-works", { maxRedirects: 0 });
    expect(response.status()).toBe(308);
    expect(response.headers().location).toBe("/product#how-it-works");
    await page.goto("/how-it-works");
    await expect(page).toHaveURL(/\/product#how-it-works$/);
    await expect(page.locator("#how-it-works")).toBeVisible();
  });

  // One test per link: a single test walking all of them outran the 30s budget.
  for (const item of HEADER_LINKS.filter((l) => l.groups)) {
    const slug = item.label.toLowerCase();
    for (const link of (item.groups ?? []).flatMap((g) => g.links)) {
      test(`the ${item.label} dropdown opens by click and reaches ${link.label}`, async ({
        page,
      }) => {
        await page.goto("/");
        const menu = page.getByTestId("marketing-menu-button");
        const mobile = await menu.isVisible();
        if (mobile) await menu.click();
        await page.getByTestId(mobile ? `marketing-menu-${slug}` : `marketing-nav-${slug}`).click();
        const panel = page.getByTestId(
          mobile ? `marketing-menu-${slug}-panel` : `marketing-nav-${slug}-panel`,
        );
        await panel.getByRole("link", { name: link.label, exact: true }).click();
        await expect(page).toHaveURL(new RegExp(`${link.href}$`));
        await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
      });
    }
  }

  test("the sitemap lists indexed pages only", async ({ request }) => {
    const xml = await (await request.get("/sitemap.xml")).text();
    for (const path of MARKETING_PATHS.filter((p) => p !== "/")) {
      expect(xml).toContain(`https://dupezero.com${path}</loc>`);
    }
    for (const path of MARKETING_UNLISTED_PATHS) expect(xml).not.toContain(path);
  });

  test("footer links all resolve, and nothing is wider than a 320px phone", async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 720 });
    // One visit per page: /pricing#roi is a section of /pricing, and a same-document
    // hash navigation returns no response.
    for (const href of new Set(
      FOOTER_COLUMNS.flatMap((c) => c.links.map((l) => l.href.split("#")[0] ?? l.href)),
    )) {
      const response = await page.goto(href);
      expect(response?.status(), href).toBe(200);
      expect(
        await page.evaluate(() => document.documentElement.scrollWidth),
        href,
      ).toBeLessThanOrEqual(320);
    }
  });
});

test("page counts follow the visitor's cookie choice across navigation", async ({ page }) => {
  const counts: string[] = [];
  page.on("response", (response) => {
    if (new URL(response.url()).pathname === "/api/site-analytics") {
      counts.push(response.request().headers()["x-dupezero-page"] ?? "");
      expect(response.status()).toBe(204);
      expect(response.request().headers().referer ?? "").toBe("");
    }
  });
  await page.goto("/contact?campaign=example");
  await page.getByRole("button", { name: "Decline page counts" }).click();
  await page.reload();
  await expect(page.getByRole("button", { name: "Allow page counts" })).toHaveCount(0);
  await page.getByRole("link", { name: "Cookies and privacy choices", exact: true }).click();
  await expect(page.getByLabel("Count visits to public pages")).not.toBeChecked();
  expect(counts).toEqual([]);
  const rememberedDataset = page.getByLabel("Remember my last dataset in each workspace");
  const workspaceAnalytics = page.getByLabel("Allow workspace interaction analytics");
  await rememberedDataset.check();
  await workspaceAnalytics.check();
  await page.getByLabel("Count visits to public pages").check();
  await page.getByRole("button", { name: "Save my choices" }).click();
  await expect(page.getByRole("status")).toContainText("saved");
  await page.reload();
  await expect(rememberedDataset).toBeChecked();
  await expect(workspaceAnalytics).toBeChecked();
  await expect(page.getByLabel("Count visits to public pages")).toBeChecked();
  await page
    .context()
    .addCookies([
      { name: "er_last_ds_example", value: "fixture", url: new URL(page.url()).origin },
    ]);
  await page.goto("/contact?campaign=example#form");
  await expect.poll(() => counts).toEqual(["/contact"]);
  await page.getByTestId("marketing-logo").click();
  await expect.poll(() => counts).toEqual(["/contact", "/"]);
  await page.getByRole("link", { name: "Cookies and privacy choices", exact: true }).click();
  await page.getByRole("button", { name: "Use necessary cookies only" }).click();
  await expect(rememberedDataset).not.toBeChecked();
  await expect(workspaceAnalytics).not.toBeChecked();
  expect(
    (await page.context().cookies()).some((cookie) => cookie.name === "er_last_ds_example"),
  ).toBe(false);
  await page.goto("/pricing");
  await page.getByRole("link", { name: "Cookies and privacy choices", exact: true }).click();
  await expect(page.getByLabel("Count visits to public pages")).not.toBeChecked();
  expect(counts).toEqual(["/contact", "/"]);
});

test("the page counter accepts only a known public page with consent", async ({ request }) => {
  const endpoint = "/api/site-analytics";
  const headers = { "sec-fetch-site": "same-origin", "x-dupezero-page": "/pricing" };
  expect((await request.post(endpoint, { headers })).status()).toBe(403);
  expect(
    (
      await request.post(endpoint, { headers: { ...headers, cookie: "er_privacy_v1=both" } })
    ).status(),
  ).toBe(403);
  const allowed = { ...headers, cookie: "er_privacy_v1=essential+pages" };
  expect((await request.post(endpoint, { headers: allowed })).status()).toBe(204);
  expect(
    (
      await request.post(endpoint, { headers: { ...allowed, "x-dupezero-page": "/login" } })
    ).status(),
  ).toBe(400);
  expect(
    (
      await request.post(endpoint, { headers: { ...allowed, "sec-fetch-site": "cross-site" } })
    ).status(),
  ).toBe(403);
});
