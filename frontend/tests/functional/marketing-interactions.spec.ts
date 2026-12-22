import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

import { DEMO_DATASETS, SOURCE_NAMES } from "../../src/components/marketing/demo/story-model";
import { expectCurrentInMainNav } from "./helpers";
import { mockPricing } from "./mock-pricing";

/**
 * The #dedupe set piece spreads the trail over several screens (one beat
 * each), so its first wire is no longer on screen when the section's top is,
 * and an off-screen wire is paused by design. Put it back in view.
 */
async function showFirstDedupeWire(page: Page) {
  await page
    .getByTestId("trail-dedupe")
    .locator('[data-node="standardize"]')
    .evaluate((node) => {
      window.scrollTo({
        top: node.getBoundingClientRect().top + window.scrollY - 120,
        behavior: "instant",
      });
    });
}

test.describe("interactive marketing", () => {
  test.beforeEach(async ({ page }) => mockPricing(page));
  test("the quiet entrance becomes the next-chapter button and leads into the audit", async ({
    page,
  }) => {
    await page.goto("/");
    await expect(page.getByTestId("marketing-hero").locator("svg.story-wires")).toHaveCount(0);
    const next = page.getByTestId("marketing-next-chapter");
    await expect(next).toBeHidden();
    await page.getByRole("link", { name: "Explore the flow" }).click();
    await expect(page).toHaveURL(/#flow$/);
    await expect(next).toBeVisible();
    await expect(next).toHaveAccessibleName(/^Next chapter: /);
    // Back at the top of the page, the button steps away again.
    await page.evaluate(() => {
      window.scrollTo({ top: 0, behavior: "instant" });
    });
    await expect(next).toBeHidden();
    // A link straight to the audit arrives on its first step, ready to scroll.
    await page.goto("/#audit");
    await expect(page.getByTestId("marketing-audit")).toHaveAttribute("data-scene", "zone");
  });

  test("Pricing is in the main navigation and prices a record count", async ({ page }) => {
    await page.goto("/");
    // Below lg the links sit behind the Menu button; either way, one visible nav.
    const menu = page.getByTestId("marketing-menu-button");
    if (await menu.isVisible()) await menu.click();
    const nav = page.getByRole("navigation", { name: "Main navigation" });
    await nav.getByRole("link", { name: "Pricing" }).click();
    await expect(page).toHaveURL(/\/pricing$/);
    await expectCurrentInMainNav(page, "Pricing");
    await page.getByTestId("pricing-records").fill("300,001");
    await expect(page.getByTestId("pricing-tier")).toHaveText("Professional");
    await page.getByTestId("pricing-records").fill("300000");
    await expect(page.getByTestId("pricing-tier")).toHaveText("Standard");
    // Nothing on the page is wider than a 320px phone.
    await page.setViewportSize({ width: 320, height: 720 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      320,
    );
  });

  test("source choices persist per dataset and stay synchronized with usage", async ({ page }) => {
    await page.goto("/#flow");
    const flow = page.getByTestId("marketing-flow");
    await flow.getByRole("button", { name: /ZoomInfo/ }).click();
    // Wires are numbered by position in SOURCE_NAMES; ZoomInfo is 7 since HubSpot.
    const zoomInfoWire = `[data-source="source-${String(SOURCE_NAMES.indexOf("ZoomInfo"))}"]`;
    await expect(flow.locator(zoomInfoWire)).toHaveCount(1);
    // WebKit native selects ignore min-height; measure the actual touch target.
    expect(
      await page.locator("#flow-dataset").evaluate((el) => el.getBoundingClientRect().height),
    ).toBeGreaterThanOrEqual(44);
    await page.locator("#flow-dataset").selectOption("1");
    await expect(flow.locator(zoomInfoWire)).toHaveCount(0);
    await page.locator("#flow-dataset").selectOption("0");
    await expect(flow.getByRole("button", { name: /ZoomInfo/ })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await page.locator("#flow-volume").fill("100");
    await expect(page.locator("#usage-volume")).toHaveValue("100");
    await expect(page.getByTestId("marketing-usage")).toContainText("25,000,000");
    // The usage section has no pickers of its own: it follows the flow's.
    await expect(page.locator("#usage-dataset")).toHaveCount(0);
    await page.locator("#flow-dataset").selectOption("1");
    await expect(page.getByTestId("usage-flow")).toContainText("Customers");
  });

  test("each dataset names its grain, and the golden record and evidence follow it", async ({
    page,
  }) => {
    await page.goto("/#dataset");
    const flow = page.getByTestId("marketing-flow");
    // Hydration gate (see the volume test below): a click before it is lost.
    await expect(flow.getByRole("button", { name: "Inspect a record" })).toBeEnabled();
    const choices = flow.getByRole("group", { name: "Example dataset" }).getByRole("button");
    await expect(choices).toHaveText([
      /Companies.*Accounts.*One golden record per account/,
      /People.*Customers.*One golden record per customer/,
      /Companies.*Suppliers.*One golden record per supplier/,
    ]);
    const golden = flow.locator('[data-node="golden"]');
    // The dedupe close-up folds the same dataset's records into the same entity.
    const closeUp = page.locator('[data-scene="dedupe"]');
    const closeUpGolden = closeUp.locator('[data-moment="reconcile"]');
    await expect(golden).toContainText("Meridian Supply");
    await expect(closeUpGolden).toContainText("Golden record · E-1042");
    await expect(closeUpGolden).toContainText("Meridian Supply");
    await choices.nth(2).click();
    await expect(closeUpGolden).toContainText("Golden record · E-2742");
    await expect(closeUpGolden).toContainText("Kestrel Fasteners");
    await expect(closeUp.locator('[data-moment="standardize"]')).toContainText("Quality list");
    await choices.nth(1).click();
    await expect(choices.nth(1)).toHaveAttribute("aria-pressed", "true");
    await expect(golden).toContainText("Nora Ellison");
    await expect(closeUpGolden).toContainText("Golden record · E-3108");
    await expect(closeUpGolden).toContainText("Nora Ellison");
    await expect(closeUp.locator('[data-moment="review"]')).toContainText("Same person.");
    await expect(page.getByTestId("trail-dedupe-panel")).toContainText("Dedupe · Customers");
    await flow.getByRole("button", { name: "Inspect a record" }).click();
    await expect(page.getByRole("dialog")).toContainText("nora.ellison@mail.example");
  });

  test("volume scrubs /pricing's record scale with keyboard control", async ({ page }) => {
    await page.goto("/#flow");
    // Wait for hydration before touching a CONTROLLED input. `#flow-volume` is
    // React-owned (`interactive-story.tsx` holds volumePosition in useState), so
    // a fill() that lands before hydration sets the DOM value and is then
    // silently reverted when React mounts and re-renders from its own default —
    // the input reads back DEFAULT_VOLUME_POSITION and the assertion below sees
    // "100,000 records across your sources" instead of the filled value.
    //
    // This is the only test in this file that interacted immediately after
    // goto(); every other one clicks something and asserts a state change first,
    // which incidentally proves hydration. So it was always racing and simply
    // won on timing until next 16.4.6 shifted hydration later (#1105) — it then
    // failed 3/3 on webkit under `--workers=2`, and still passed when run alone.
    //
    // "Inspect a record" is `disabled={!ready}` where `ready` is set in
    // story-flow's mount effect, which makes it a pure hydration gate.
    // Deliberately not `data-still`, which also depends on reduced motion.
    const flow = page.getByTestId("marketing-flow");
    await expect(flow.getByRole("button", { name: "Inspect a record" })).toBeEnabled();
    const slider = page.locator("#flow-volume");
    // The pricing unit on /pricing's own log scale: 10K at the start, 25M at
    // the end, 500,000 (their geometric mean) half way.
    await slider.fill("50");
    await expect(slider).toHaveAttribute("aria-valuetext", "500,000 records across your sources");
    await expect(page.locator("#usage-volume")).toHaveValue("50");
    await slider.fill("50.25");
    await expect(slider).toHaveAttribute("aria-valuetext", "510,000 records across your sources");
    await slider.focus();
    await page.keyboard.press("ArrowRight");
    expect(Number(await slider.inputValue())).toBeGreaterThan(50.25);
    await page.keyboard.press("Home");
    await expect(slider).toHaveAttribute("aria-valuetext", "10,000 records across your sources");
    await page.keyboard.press("End");
    await expect(slider).toHaveAttribute(
      "aria-valuetext",
      "25,000,000 records across your sources",
    );
    await page.locator("#usage-volume").fill("25");
    await expect(slider).toHaveValue("25");
    await expect(slider).toHaveAttribute("aria-valuetext", "70,700 records across your sources");
  });

  test("the workload ends in a price, and /pricing opens on the same count", async ({ page }) => {
    await page.goto("/#usage");
    await expect(
      page.getByTestId("marketing-flow").getByRole("button", { name: "Inspect a record" }),
    ).toBeEnabled();
    const usage = page.getByTestId("marketing-usage");
    const tier = page.getByTestId("usage-tier");
    // The sr-only copy: the rolling layers hold the old value while they roll.
    const estimate = page.getByTestId("usage-estimate").locator(".sr-only");
    await expect(tier).toHaveText("Standard");
    await expect(estimate).toHaveText("$1,875");
    // A source moves nothing on the price: only the record count does. The
    // sources are picked once, in the flow, and the usage section follows.
    const flow = page.getByTestId("marketing-flow");
    await flow.getByRole("button", { name: /Shopify/ }).click();
    await expect(flow.getByRole("button", { name: /Shopify/ })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(usage.locator(".story-usage-summary strong").nth(1)).toHaveText("5");
    await expect(estimate).toHaveText("$1,875");
    // Above the largest tier there is no list price.
    await page.locator("#usage-volume").fill("90");
    await expect(page.getByTestId("usage-estimate")).toHaveText("Talk to us");
    await expect(tier).toHaveText("Above 2,500,000");
    // 1,090,000 records: Enterprise.
    await page.locator("#usage-volume").fill("60");
    await expect(tier).toHaveText("Enterprise");
    await expect(estimate).toHaveText("$7,500");
    await page.getByTestId("usage-pricing-link").click();
    await expect(page).toHaveURL(/\/pricing\?records=1090000#calculator$/);
    await expect(page.getByTestId("pricing-records")).toHaveValue("1,090,000");
    await expect(page.getByTestId("pricing-tier")).toHaveText("Enterprise");
    await expect(page.getByTestId("pricing-selected")).toContainText("$7,500");
    await expect(page.getByTestId("pricing-calculator")).toBeInViewport();
  });

  test("the marketing site is always dark and offers no theme control", async ({ page }) => {
    await page.emulateMedia({ colorScheme: "light" });
    // A choice stored by the app's own toggle must not carry over.
    await page.addInitScript(() => {
      localStorage.setItem("theme", "light");
    });
    for (const path of ["/", "/solutions", "/pricing", "/docs"]) {
      await page.goto(path);
      await expect(page.locator("html")).toHaveClass("dark");
    }
    await expect(page.getByRole("button", { name: /Switch to (light|dark) mode/ })).toHaveCount(0);
  });

  // The story scrolls freely (snap scrolling was removed on purpose): a partial
  // scroll stays where the reader left it, and the next-chapter button moves on.
  test("a partial scroll stays put, and the next-chapter button moves on", async ({ page }) => {
    await page.goto("/");
    await expect(page.getByRole("button", { name: "Pause pipeline" })).toBeEnabled();
    const target = await page.locator("#flow").evaluate((node) => {
      const destination = node.getBoundingClientRect().top + scrollY - 64;
      // Past the opening film's last beat, short of the flow.
      const partial = Math.round(destination - window.innerHeight * 0.4);
      window.scrollTo({ top: partial, behavior: "instant" });
      return partial;
    });
    await page.waitForTimeout(800);
    expect(Math.abs((await page.evaluate(() => scrollY)) - target)).toBeLessThan(2);
    await page.getByTestId("marketing-next-chapter").click();
    await expect
      .poll(() =>
        page.locator("#flow").evaluate((node) => Math.abs(node.getBoundingClientRect().top - 64)),
      )
      .toBeLessThan(2);
  });

  // Free scrolling (snap was removed on purpose): a touch swipe moves the page
  // with the finger, and the page then stays where the swipe left it.
  test("a short touch swipe scrolls the page and is not pulled back", async ({
    page,
    browserName,
    isMobile,
  }) => {
    test.skip(
      browserName !== "chromium" || !isMobile,
      "CDP dispatches real touch input in Chromium",
    );
    await page.setViewportSize({ width: 375, height: 667 });
    await page.goto("/#dedupe");
    await expect(page.getByRole("button", { name: "Pause pipeline" })).toBeEnabled();
    const before = await page.evaluate(() => scrollY);
    const input = await page.context().newCDPSession(page);
    await input.send("Input.dispatchTouchEvent", {
      type: "touchStart",
      touchPoints: [{ x: 180, y: 560 }],
    });
    for (let step = 1; step <= 8; step++) {
      await input.send("Input.dispatchTouchEvent", {
        type: "touchMove",
        touchPoints: [{ x: 180, y: 560 - step * 20 }],
      });
      await page.waitForTimeout(16);
    }
    await input.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await expect.poll(() => page.evaluate(() => scrollY)).toBeGreaterThan(before + 80);
    await page.waitForTimeout(800);
    const settled = await page.evaluate(() => scrollY);
    await page.waitForTimeout(500);
    expect(Math.abs((await page.evaluate(() => scrollY)) - settled)).toBeLessThan(2);
  });

  test("narrow phones fit the viewport and visibly move records", async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 568 });
    await page.goto("/#dedupe");
    await expect(page.getByRole("button", { name: "Pause pipeline" })).toBeEnabled();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
    const diagram = page.getByTestId("trail-dedupe");
    await diagram.evaluate((node) => {
      node.scrollIntoView();
    });
    const packet = diagram.locator(".story-wires:not(.story-transmission) [data-packet]").first();
    const position = () =>
      packet.evaluate((node) => {
        const rect = node.getBoundingClientRect();
        const parent = node.closest(".trail-diagram")?.getBoundingClientRect();
        return { x: rect.x - (parent?.x ?? 0), y: rect.y - (parent?.y ?? 0), width: rect.width };
      });
    await expect
      .poll(() => packet.evaluate((node) => node.getAnimations()[0]?.playState))
      .toBe("running");
    const before = await position();
    expect(before.width).toBeGreaterThan(5);
    await expect
      .poll(async () => {
        const after = await position();
        return Math.hypot(after.x - before.x, after.y - before.y);
      })
      .toBeGreaterThan(3);
  });

  test("the footer stays reachable after scrolling and opening the FAQ", async ({
    page,
    isMobile,
  }) => {
    await page.goto("/");
    const bottomGap = () =>
      page.evaluate(() => document.documentElement.scrollHeight - innerHeight - scrollY);
    await page.evaluate(() => {
      window.scrollTo({ top: document.documentElement.scrollHeight, behavior: "instant" });
    });
    await expect.poll(bottomGap).toBeLessThan(3);
    await page.waitForTimeout(800);
    expect(await bottomGap()).toBeLessThan(3);
    await page.getByTestId("marketing-faq").locator("summary").last().click();
    await page.evaluate(() => {
      window.scrollTo({ top: document.documentElement.scrollHeight, behavior: "instant" });
    });
    if (!isMobile) await page.mouse.wheel(0, 600);
    await page.waitForTimeout(800);
    expect(await bottomGap()).toBeLessThan(3);
    // The footer's last link: Sign in sits near the top of a footer taller than a phone screen.
    await expect(
      page.getByTestId("marketing-footer").getByRole("link", { name: "Terms" }),
    ).toBeInViewport();
  });

  test("removing every source stops the stream and explains the next action", async ({ page }) => {
    await page.goto("/#flow");
    const flow = page.getByTestId("marketing-flow");
    await expect(flow.getByRole("button", { name: "Inspect a record" })).toBeEnabled();
    // The page opens on the first dataset; take away each of its sources.
    for (const i of DEMO_DATASETS[0].sources) {
      await flow.getByRole("button", { name: new RegExp(SOURCE_NAMES[i]) }).click();
    }
    await expect(flow).toContainText("Choose a source above to start the flow.");
    await expect(page.getByTestId("pipeline-demo").locator("[data-packet]")).toHaveCount(0);
    await expect(page.getByTestId("trail-bridges").locator("[data-packet]")).toHaveCount(0);
    await expect(page.getByTestId("usage-flow")).toContainText("Choose a source to start");
    await flow.getByRole("button", { name: /Custom API/ }).click();
    await expect(flow.locator('[data-source="source-5"]')).toHaveCount(1);
  });

  test("each wire starts at the source button the reader picked", async ({ page }) => {
    await page.goto("/#flow");
    const flow = page.getByTestId("marketing-flow");
    await expect(flow.getByRole("button", { name: "Inspect a record" })).toBeEnabled();
    await flow.getByRole("button", { name: /ZoomInfo/ }).click();
    // One wire per pressed button, each beginning within 2px of the middle of
    // that button's bottom edge. Buttons sit in SOURCE_NAMES order.
    const offsets = () =>
      page.getByTestId("trail-ingress-panel").evaluate((panel) => {
        const graph = panel.querySelector('[data-testid="trail-ingress"]')?.getBoundingClientRect();
        const buttons = Array.from(panel.querySelectorAll(".trail-source-picker button"));
        const wires = panel.querySelectorAll('[data-source^="source-"]').length;
        const pressed = buttons.flatMap((button, index) =>
          button.getAttribute("aria-pressed") === "true" ? [{ button, index }] : [],
        );
        if (!graph || !pressed.length || wires !== pressed.length) return [Infinity];
        return pressed.map(({ button, index }) => {
          const path = panel.querySelector<SVGPathElement>(
            `[data-source="source-${String(index)}"] [data-flow-path]`,
          );
          if (!path) return Infinity;
          const start = path.getPointAtLength(0);
          const box = button.getBoundingClientRect();
          return Math.max(
            Math.abs(start.x - (box.x + box.width / 2 - graph.x)),
            Math.abs(start.y - (box.bottom - graph.y)),
          );
        });
      });
    const startsAtButtons = async () => (await offsets()).every((offset) => offset <= 2);
    await expect.poll(startsAtButtons).toBe(true);
    // A dataset switch changes which buttons are pressed; a resize moves them.
    await page.locator("#flow-dataset").selectOption("2");
    await expect.poll(startsAtButtons).toBe(true);
    await page.setViewportSize({ width: 760, height: 900 });
    await expect.poll(startsAtButtons).toBe(true);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
  });

  test("every selected source crosses the legend and continues onto the dataset wire", async ({
    page,
  }) => {
    await page.goto("/#flow");
    const diagram = page.getByTestId("trail-ingress");
    const packets = diagram.locator("[data-source] [data-packet]:first-child");
    await expect(packets).toHaveCount(DEMO_DATASETS[0].sources.length);
    await expect.poll(() => packets.first().evaluate((p) => p.getAnimations().length)).toBe(1);

    const crossings = await packets.evaluateAll((nodes) => {
      const card = document.querySelector('[data-node="delivery"]')?.getBoundingClientRect();
      if (!card) throw new Error("Missing source records card");
      const center = card.left + card.width / 2;
      return nodes.map((node) => {
        const animation = node.getAnimations()[0];
        const timing = animation?.effect?.getTiming();
        if (!animation || !timing) throw new Error("Missing source record animation");
        animation.pause();
        const duration = Number(timing.duration);
        // Seek the real sprite through a cycle. Its source glyph must pass
        // through the legend, then turn left on the wire below the card.
        let inside = false;
        for (let step = 0; step < 240; step++) {
          animation.currentTime = duration + (timing.delay ?? 0) + (step / 240) * duration;
          const box = node.getBoundingClientRect();
          const x = box.left + box.width / 2;
          const y = box.top + box.height / 2;
          if (Number(getComputedStyle(node).opacity) < 0.95) continue;
          if (Math.abs(x - center) < 2 && y > card.bottom - 40 && y < card.bottom) inside = true;
          if (inside && x < center - 32 && Math.abs(y - card.bottom - 12) < 2) {
            return {
              source: node.getAttribute("data-mark-source"),
              time: animation.currentTime % duration,
            };
          }
        }
        throw new Error(
          `Record from ${node.getAttribute("data-mark-source") ?? "unknown source"} disappeared at the legend`,
        );
      });
    });
    expect(crossings.map((c) => c.source)).toEqual(
      DEMO_DATASETS[0].sources.map((i) => SOURCE_NAMES[i]),
    );
    // Coincident marks hide one another once paths converge, even at full opacity.
    expect(new Set(crossings.map((c) => c.time)).size).toBe(crossings.length);
  });

  test("the key lists exactly the selected sources, then the four stages", async ({ page }) => {
    await page.goto("/#flow");
    const flow = page.getByTestId("marketing-flow");
    await expect(flow.getByRole("button", { name: "Inspect a record" })).toBeEnabled();
    const key = page.getByTestId("ingress-key");
    const names = (indexes: readonly number[]) =>
      [...indexes].sort((a, b) => a - b).map((i) => SOURCE_NAMES[i] ?? "");
    const opening = DEMO_DATASETS[0].sources;
    await expect(key.locator("[data-key-source]")).toHaveText(names(opening));
    await flow.getByRole("button", { name: /Shopify/ }).click();
    const shopify = SOURCE_NAMES.indexOf("Shopify");
    await expect(key.locator("[data-key-source]")).toHaveText(names([...opening, shopify]));
    await flow.getByRole("button", { name: /Shopify/ }).click();
    await expect(key.locator("[data-key-source]")).toHaveText(names(opening));
    await expect(key.locator("[data-key-stage]")).toHaveText([
      "Raw",
      "Cleaned",
      "Matched",
      "Golden",
    ]);
  });

  test("a record mark carries its source until it becomes one golden mark", async ({ page }) => {
    await page.goto("/#flow");
    const flow = page.getByTestId("marketing-flow");
    await expect(flow.getByRole("button", { name: "Inspect a record" })).toBeEnabled();
    const ingress = page.getByTestId("trail-ingress");
    // The selected Salesforce records carry their source identifier.
    const salesforce = ingress.locator('[data-source="source-1"] [data-packet]').first();
    await expect(salesforce).toHaveAttribute("data-mark-source", "Salesforce");
    await expect(salesforce.locator('[data-glyph="Salesforce"]')).toHaveCount(1);
    // SFTP has its own text identifier.
    await flow.getByRole("button", { name: /SFTP/ }).click();
    await expect(
      ingress.locator('[data-source="source-2"] [data-packet] [data-glyph]').first(),
    ).toHaveText("FT");
    // From reconcile on, the trail carries one golden mark, a tick per source:
    // the opening four and SFTP.
    const golden = page.getByTestId("trail-bridges").locator('[data-packet][data-kind="golden"]');
    await expect(golden.first()).toBeAttached();
    await expect(golden.first().locator("line")).toHaveCount(DEMO_DATASETS[0].sources.length + 1);
  });

  test("reduced motion shows the hand-off poster: marked sources, then one golden mark", async ({
    page,
  }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/#dedupe");
    const collapse = page.getByTestId("mark-collapse");
    const count = DEMO_DATASETS[0].sources.length;
    await expect(collapse.locator("[data-collapse-source]")).toHaveCount(count);
    await expect(collapse.locator("[data-collapse-source] [data-glyph]")).toHaveCount(count);
    await expect(collapse.locator("[data-collapse-golden] line")).toHaveCount(count);
    for (const part of await collapse
      .locator("[data-collapse-source], [data-collapse-golden]")
      .all())
      await expect(part).toHaveCSS("opacity", "1");
    await collapse.scrollIntoViewIfNeeded();
    await page.waitForTimeout(300);
    expect(await collapse.evaluate((node) => node.getAnimations({ subtree: true }).length)).toBe(0);
  });

  test("the hand-off plays on screen and holds when the pipeline pauses", async ({ page }) => {
    await page.goto("/#dedupe");
    const collapse = page.getByTestId("mark-collapse");
    await collapse.scrollIntoViewIfNeeded();
    await expect(collapse).toHaveAttribute("data-playing", "true");
    await expect
      .poll(() =>
        collapse.evaluate((node) =>
          node.getAnimations({ subtree: true }).every((a) => a.playState === "running"),
        ),
      )
      .toBe(true);
    await page.getByRole("button", { name: "Pause pipeline" }).click();
    await collapse.scrollIntoViewIfNeeded();
    await expect(collapse).toHaveAttribute("data-playing", "false");
  });

  test("the hand-off comes back when a source is picked again", async ({ page }) => {
    await page.goto("/#flow");
    const flow = page.getByTestId("marketing-flow");
    await expect(flow.getByRole("button", { name: "Inspect a record" })).toBeEnabled();
    for (const i of DEMO_DATASETS[0].sources) {
      await flow.getByRole("button", { name: new RegExp(SOURCE_NAMES[i]) }).click();
    }
    const collapse = page.getByTestId("mark-collapse");
    await expect(collapse).toHaveCount(0);
    await flow.getByRole("button", { name: /Shopify/ }).click();
    await collapse.scrollIntoViewIfNeeded();
    await expect(collapse.locator("[data-collapse-source]")).toHaveCount(1);
    await expect(collapse).toHaveAttribute("data-playing", "true");
  });

  // One way forward: the floating chapter button. The sections carry no
  // in-page "Next" links of their own to compete with it.
  test("the trail crosses section boundaries and the chapter button is the one way on", async ({
    page,
  }) => {
    await page.goto("/#flow");
    const bridges = page.getByTestId("trail-bridges");
    await expect(bridges.locator(".dz-flow-wire")).toHaveCount(5);
    await expect(page.getByRole("link", { name: /^Next \// })).toHaveCount(0);
    const next = page.getByTestId("marketing-next-chapter");
    await expect(next).toHaveAccessibleName("Next chapter: Dataset");
    await next.click();
    await expect
      .poll(() =>
        page.locator("#dataset").evaluate((e) => Math.abs(e.getBoundingClientRect().top - 64)),
      )
      .toBeLessThan(3);
    await page.goto("/#questions");
    await page.getByTestId("marketing-faq").locator("summary").first().click();
    await expect(page.getByTestId("marketing-faq").locator("details").first()).toHaveAttribute(
      "open",
      "",
    );
  });

  test("pipeline playback pauses and resumes without resetting", async ({ page }) => {
    await page.goto("/#flow");
    const demo = page.getByTestId("pipeline-demo");
    await showFirstDedupeWire(page);
    const packet = page.getByTestId("trail-dedupe").locator("[data-packet]").first();
    const clock = () => packet.evaluate((e) => Number(e.getAnimations()[0]?.currentTime ?? 0));
    await expect.poll(clock).toBeGreaterThan(100);
    // Clicking the toolbar scrolls it into view, which can take the wire off
    // screen again; bring it back before every reading.
    await demo.getByRole("button", { name: "Pause pipeline" }).click();
    await showFirstDedupeWire(page);
    await packet.evaluate(async (e) => {
      await e.getAnimations()[0]?.ready;
    });
    const stopped = await clock();
    await page.waitForTimeout(250);
    expect(Math.abs((await clock()) - stopped)).toBeLessThan(40);
    await demo.getByRole("button", { name: "Resume pipeline" }).click();
    await showFirstDedupeWire(page);
    await expect.poll(clock).toBeGreaterThan(stopped + 100);
  });

  test("offscreen trails stop and transmitted light follows the same record", async ({ page }) => {
    await page.goto("/#dedupe");
    await showFirstDedupeWire(page);
    const normal = page
      .getByTestId("trail-dedupe")
      .locator(".story-wires:not(.story-transmission) [data-packet]")
      .first();
    const glow = page
      .getByTestId("trail-dedupe")
      .locator(".story-transmission [data-packet]")
      .first();
    await expect
      .poll(() => normal.evaluate((node) => Number(node.getAnimations()[0]?.currentTime ?? 0)))
      .toBeGreaterThan(100);
    const offscreen = page.getByTestId("trail-ingress").locator("[data-packet]").first();
    await expect
      .poll(() => offscreen.evaluate((node) => node.getAnimations()[0]?.playState))
      .toBe("paused");
    await page.getByRole("button", { name: "Pause pipeline" }).click();
    await normal.evaluate(async (node) => {
      await node.getAnimations()[0]?.ready;
    });
    const recordTime = await normal.evaluate((node) =>
      Number(node.getAnimations()[0]?.currentTime),
    );
    const lightTime = await glow.evaluate((node) => Number(node.getAnimations()[0]?.currentTime));
    expect(Math.abs(recordTime - lightTime)).toBeLessThan(1);
    // Read both boxes in one frame: anchor scrolling can still be settling
    // even though packet playback is paused.
    const separation = await normal.evaluate((node) => {
      const echo = node
        .closest(".trail-diagram")
        ?.querySelector(".story-transmission [data-packet]");
      if (!echo) throw new Error("Transmitted light is missing");
      const record = node.getBoundingClientRect();
      const light = echo.getBoundingClientRect();
      return {
        x: Math.abs(record.x + record.width / 2 - light.x - light.width / 2),
        y: Math.abs(record.y + record.height / 2 - light.y - light.height / 2),
      };
    });
    expect(separation.x).toBeLessThan(1);
    expect(separation.y).toBeLessThan(1);
  });

  // Where scrolling does not drive the audit (reduced motion), a clock plays it
  // once the visitor asks; marketing-scenes.spec.ts covers the scrolled film.
  test("audit holds its clock while paused, waits for the call, and plays through", async ({
    page,
  }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    // Browsers can queue multiple entries for the same target in one callback.
    // Reproduce the shard-only failure: an old offscreen observation arrives
    // in the same batch as the current visible observation (and vice versa).
    await page.addInitScript(() => {
      const NativeObserver = window.IntersectionObserver;
      window.IntersectionObserver = class extends NativeObserver {
        constructor(callback: IntersectionObserverCallback, options?: IntersectionObserverInit) {
          super((entries, observer) => {
            const latest = entries.at(-1);
            if (latest?.target.id === "audit") {
              const stale: IntersectionObserverEntry = {
                time: latest.time - 1,
                target: latest.target,
                rootBounds: latest.rootBounds,
                boundingClientRect: latest.boundingClientRect,
                intersectionRect: latest.intersectionRect,
                intersectionRatio: latest.isIntersecting ? 0 : 1,
                isIntersecting: !latest.isIntersecting,
              };
              callback([stale, ...entries], observer);
            } else {
              callback(entries, observer);
            }
          }, options);
        }
      };
    });
    await page.goto("/#audit");
    const audit = page.getByTestId("marketing-audit");
    await audit.getByRole("button", { name: "Walk through the audit" }).click();
    await expect(audit).toHaveAttribute("data-running", "true");
    await audit.getByRole("button", { name: "Pause audit" }).click();
    await expect(audit.getByRole("button", { name: "Resume audit" })).toBeVisible();
    await expect(page).toHaveURL(/#audit$/);
    const clock = () =>
      audit
        .locator(".story-audit-clock")
        .evaluate((e) => Number(e.getAnimations()[0]?.currentTime ?? 0));
    await audit.locator(".story-audit-clock").evaluate(async (e) => {
      await e.getAnimations()[0]?.ready;
    });
    const time = await clock();
    await page.waitForTimeout(250);
    expect(Math.abs((await clock()) - time)).toBeLessThan(40);
    // Clicking Pause scrolled the button into view, and with free scrolling the
    // audit can now sit mostly above the fold; the flow locks while it is on screen.
    await audit.evaluate((node) => {
      node.scrollIntoView({ block: "start", behavior: "instant" });
    });
    await expect(page.locator("#flow-dataset")).toBeDisabled();
    await page.locator("#flow").evaluate((node) => {
      node.scrollIntoView({ block: "start", behavior: "instant" });
    });
    await expect(page.locator("#flow-dataset")).toBeEnabled();
    await audit.evaluate((node) => {
      node.scrollIntoView({ block: "start", behavior: "instant" });
    });
    await expect(page.locator("#flow-dataset")).toBeDisabled();
    await audit.getByRole("button", { name: "Resume audit" }).click();
    // The film plays to the first decision and waits there: a wait is not
    // playing, so the configuration is free again while the visitor thinks.
    await expect(audit).toHaveAttribute("data-scene", "call", { timeout: 10000 });
    await expect(audit).toHaveAttribute("data-running", "false");
    await expect(page.locator("#flow-dataset")).toBeEnabled();
    await audit.getByRole("button", { name: "Play it for me" }).click();
    await expect(audit).toHaveAttribute("data-scene", "holds", { timeout: 20000 });
    await expect(audit).toHaveAttribute("data-running", "false", { timeout: 10000 });
    await expect(audit.getByRole("status")).toContainText("your rules hold");
    await expect(page.locator("#flow-dataset")).toBeEnabled();
    await audit.getByRole("button", { name: "Replay audit" }).click();
    await expect(audit).toHaveAttribute("data-scene", "zone");
  });

  test("record evidence is keyboard accessible @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/#flow");
    const inspect = page.getByRole("button", { name: "Inspect a record" });
    await expect(inspect).toBeEnabled();
    await inspect.focus();
    await page.keyboard.press("Enter");
    const dialog = page.getByRole("dialog");
    await expect(dialog).toContainText("meridiansupply.example");
    await expect(dialog).toHaveScreenshot("marketing-record-decision.png");
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
  });

  test("reduced motion shows the poster, moves nothing, and can still be walked through", async ({
    page,
  }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/#audit");
    const audit = page.getByTestId("marketing-audit");
    await expect(audit).toHaveAttribute("data-scene", "holds");
    await expect(audit).toHaveAttribute("data-still", "true");
    await expect(audit).toHaveAttribute("data-running", "false");
    await expect(audit).toContainText("Kept apart by your never-match rule");
    // Nothing in the stage animates, and nothing starts on its own.
    expect(
      await page
        .locator("#audit-stage")
        .evaluate((node) => node.getAnimations({ subtree: true }).length),
    ).toBe(0);
    await page.waitForTimeout(600);
    await expect(audit).toHaveAttribute("data-scene", "holds");
    await audit.getByRole("button", { name: "Walk through the audit" }).click();
    await expect(audit).toHaveAttribute("data-scene", "zone");
  });

  test("the story and docs remain meaningful without JavaScript", async ({ browser }) => {
    const context = await browser.newContext({ javaScriptEnabled: false });
    const page = await context.newPage();
    await page.goto("/");
    await expect(page.getByRole("heading", { name: /Your organization/ })).toBeVisible();
    await page.getByTestId("marketing-faq").locator("summary").first().click();
    await expect(page.getByTestId("marketing-faq").locator("details").first()).toHaveAttribute(
      "open",
      "",
    );
    await page.goto("/docs");
    await page.locator('[data-testid="docs-operation"]').first().locator("summary").click();
    await expect(page.locator('[data-testid="docs-operation"]').first()).toHaveAttribute(
      "open",
      "",
    );
    await context.close();
  });

  for (const theme of ["light", "dark"]) {
    test(`story and docs have no serious accessibility violations in ${theme}`, async ({
      page,
    }) => {
      await page.addInitScript((value) => {
        localStorage.setItem("theme", value);
      }, theme);
      await page.emulateMedia({ reducedMotion: "reduce" });
      for (const route of ["/", "/docs"]) {
        await page.goto(route);
        const result = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa"]).analyze();
        expect(
          result.violations.filter((v) => v.impact === "serious" || v.impact === "critical"),
        ).toEqual([]);
      }
    });
  }

  test("audit poster visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/#audit");
    await expect(page.getByTestId("marketing-audit")).toHaveAttribute("data-scene", "holds");
    await page.addStyleTag({ content: '[data-testid="marketing-header"] { visibility: hidden; }' });
    await expect(page.getByTestId("marketing-audit")).toHaveScreenshot("marketing-audit.png");
  });
});
