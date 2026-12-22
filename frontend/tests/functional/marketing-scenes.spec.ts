import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Locator, type Page } from "@playwright/test";

import { CHAPTERS } from "../../src/components/marketing/chapters";
import { framesSettled, nextControlKey } from "./helpers";
import { mockPricing } from "./mock-pricing";
import { recordAnimations, seenAnimations } from "./motion";

test.describe("marketing scenes and cuts", () => {
  // The next-chapter button walks CHAPTERS, and a section the list forgets is
  // skipped without a sound. So the list is held to the page: every story
  // section is a chapter, and every chapter is on the page, in page order.
  test("the chapter list names every story section, in page order", async ({ page }) => {
    await page.goto("/");
    const sections = await page
      .locator(".marketing-story section[id]")
      .evaluateAll((nodes) => nodes.map((node) => node.id));
    const ids: string[] = CHAPTERS.map((chapter) => chapter.id);
    expect(sections.length).toBeGreaterThan(0);
    for (const id of sections) expect(ids).toContain(id);

    const tops = await page.evaluate(
      (chapterIds) =>
        chapterIds.map((id) => {
          const node = document.getElementById(id);
          return node ? node.getBoundingClientRect().top + window.scrollY : null;
        }),
      ids,
    );
    expect(tops).not.toContain(null);
    expect(tops).toEqual([...tops].sort((a, b) => (a ?? 0) - (b ?? 0)));
  });

  // A cut between pages (cut.tsx) is an animation over a navigation that has
  // already happened: the new page must be there, interactive, and error-free.
  test("moving between marketing pages lands on the new page", async ({ page, isMobile }) => {
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.goto("/product");
    const link = page.locator('main a[href="/features/matching"]').first();
    await link.scrollIntoViewIfNeeded();
    await link.click();
    await expect(page).toHaveURL(/\/features\/matching$/);
    await expect(page.getByTestId("page-matching")).toBeVisible();
    await expect(page.getByRole("heading", { level: 1 })).toHaveText(/Matching rules/);
    // The header stays usable straight after the cut.
    if (!isMobile) {
      await page.getByTestId("marketing-header").getByRole("link", { name: "Pricing" }).click();
      await expect(page).toHaveURL(/\/pricing$/);
      await expect(page.getByTestId("pricing-page")).toBeVisible();
    }
    expect(errors).toEqual([]);
  });

  test("with reduced motion the cut is instant", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/product");
    const link = page.locator('main a[href="/features/review"]').first();
    await link.scrollIntoViewIfNeeded();
    await link.click();
    await expect(page.getByTestId("page-review")).toBeVisible();
    // No cut animation is left running once the page is there. Matched by
    // animation name only: reading `effect.pseudoElement` off a finished
    // view-transition animation is exactly the kind of access that has to
    // survive its pseudo-element being torn down.
    const running = await page.evaluate(
      () =>
        document
          .getAnimations()
          .filter(
            (animation) =>
              animation instanceof CSSAnimation &&
              (animation.animationName.startsWith("marketing-cut") ||
                animation.animationName.startsWith("page-morph")) &&
              animation.playState === "running",
          ).length,
    );
    expect(running).toBe(0);
  });
});

// #1621: a reader who went from home to Product › Overview saw the old page
// for about half a second. Measured on a production build: the click commits
// in ~70 ms once the page is prefetched, and then the cut itself held the old
// page's picture for 150 ms and the new one back for another 150 ms before a
// 380 ms rise. These hold the three parts of the fix: pages are fetched on
// intent, the menu shuts on the click, and the old picture is gone on commit.
test.describe("a navigation from the header is clean (#1621)", () => {
  test.skip(({ isMobile }) => isMobile, "the header's dropdowns are the desktop nav");

  test("pointing at a dropdown fetches the pages it lists, before it opens", async ({ page }) => {
    await page.goto("/pricing");
    const prefetched = page.waitForRequest(
      (request) =>
        new URL(request.url()).pathname.startsWith("/solutions/") &&
        request.headers()["next-router-prefetch"] !== undefined,
      { timeout: 5_000 },
    );
    await page.getByTestId("marketing-nav-solutions").hover();
    await prefetched;
    await expect(page.getByTestId("marketing-nav-solutions-panel")).toBeHidden();
  });

  test("the menu shuts on the click, not when the next page arrives", async ({ page }) => {
    await page.goto("/pricing");
    // Hold the destination's payload back, the way a slow network would, so
    // the moment between the click and the commit is long enough to look at.
    await page.route(/\/integrations\?_rsc=/, async (route) => {
      await new Promise((resolve) => setTimeout(resolve, 1_500));
      await route.continue();
    });
    await page.getByTestId("marketing-nav-product").click();
    const panel = page.getByTestId("marketing-nav-product-panel");
    await expect(panel).toBeVisible();
    await panel.getByRole("link", { name: "Integrations" }).click();
    await expect(panel).toBeHidden({ timeout: 300 });
    await expect(page).toHaveURL(/\/integrations$/);
  });

  test("the old page's picture is gone as soon as the new page commits", async ({ page }) => {
    await page.goto("/pricing");
    await page.getByTestId("marketing-nav-product").click();
    // Every cut animation that runs, with its timing, sampled per frame by name
    // (a view-transition pseudo-element must never be reached into).
    await page.evaluate(() => {
      const seen: Record<string, { duration: number; delay: number }> = {};
      (window as unknown as { __cut: typeof seen }).__cut = seen;
      const tick = () => {
        for (const animation of document.getAnimations()) {
          if (!(animation instanceof CSSAnimation)) continue;
          if (!animation.animationName.startsWith("marketing-cut")) continue;
          const timing = animation.effect?.getTiming();
          seen[animation.animationName] = {
            duration: Number(timing?.duration ?? 0),
            delay: timing?.delay ?? 0,
          };
        }
        requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });
    await page
      .getByTestId("marketing-nav-product-panel")
      .getByRole("link", { name: "Overview" })
      .click();
    await expect(page.getByTestId("page-product")).toBeVisible();
    await page.waitForTimeout(600);
    const cut = await page.evaluate(
      () =>
        (window as unknown as { __cut: Record<string, { duration: number; delay: number }> }).__cut,
    );
    // A pushed transition is best-effort under load (#1551): when the browser
    // skipped it there is nothing to hold, so say so rather than fail.
    if (!("marketing-cut-in" in cut)) {
      test.info().annotations.push({ type: "skipped-transition", description: "no cut ran" });
      return;
    }
    expect(cut["marketing-cut-out"], "the old picture must not fade out over time").toBeUndefined();
    const cutIn = cut["marketing-cut-in"];
    expect(cutIn.delay, "the new page must not wait").toBe(0);
    expect(cutIn.duration).toBeLessThanOrEqual(240);
  });
});

test.describe("the card that opens into its page", () => {
  // Every animation name that starts during the next navigation, recorded by
  // the shared instrument (./motion) the app's motion guard also uses.
  // `page-morph-surface` runs on the moving box only when React paired the
  // card with the destination's heading; an unpaired element plays the cut.
  test("a /product card opens into the heading of the page it leads to", async ({ page }) => {
    await page.goto("/product");
    const link = page.getByRole("link", { name: "More about golden records" });
    await link.scrollIntoViewIfNeeded();
    await recordAnimations(page);
    await link.click();
    await expect(page.getByTestId("page-golden-records")).toBeVisible();
    await expect.poll(() => seenAnimations(page)).toContain("page-morph-surface");
    await expect(page.getByRole("heading", { level: 1 })).toHaveText(/One record you can trust/);
  });

  test("the home page's golden record opens into the golden-records page", async ({ page }) => {
    await page.goto("/#egress");
    const link = page.getByRole("link", { name: "How a golden record is built" });
    await link.scrollIntoViewIfNeeded();
    await recordAnimations(page);
    await link.click();
    await expect(page.getByTestId("page-golden-records")).toBeVisible();
    await expect.poll(() => seenAnimations(page)).toContain("page-morph-surface");
  });
});

test.describe("the opening record film", () => {
  const stage = (page: Page) => page.getByTestId("film-stage");
  const count = (page: Page) => stage(page).locator(".film-count strong");
  const beat = (page: Page, id: string) =>
    page.evaluate((target) => {
      const node = document.getElementById(target);
      if (!node) throw new Error(`no beat ${target}`);
      const box = node.getBoundingClientRect();
      window.scrollTo({
        top: box.top + window.scrollY + box.height / 2 - (window.innerHeight + 64) / 2,
        behavior: "instant",
      });
    }, id);

  // The reader's scroll is the playhead, in both directions: the picture and
  // the count of records still standing both follow it.
  test("scrubs from many records to one golden record each, and back", async ({ page }) => {
    await page.goto("/");
    await expect(stage(page)).toHaveAttribute("data-beat", "0");
    const start = Number(await count(page).textContent());
    expect(start).toBeGreaterThan(17);

    await beat(page, "film-review");
    await expect(stage(page)).toHaveAttribute("data-beat", "4");
    await expect(count(page)).toHaveText("17");
    await beat(page, "film-golden");
    await expect(count(page)).toHaveText("16");
    // Pinned under the header while the track passes.
    expect((await stage(page).boundingBox())?.y).toBeCloseTo(64, 0);

    await beat(page, "film-sources");
    await expect(count(page)).toHaveText(String(start));
  });

  // The stage ends with its section: it must never hang over the flow below.
  test("leaves with its section", async ({ page }) => {
    await page.goto("/");
    await page.evaluate(() => {
      const flow = document.getElementById("flow");
      if (!flow) throw new Error("no flow");
      window.scrollTo({
        top: flow.getBoundingClientRect().top + window.scrollY - window.innerHeight / 2,
        behavior: "instant",
      });
    });
    const [film, flow] = await Promise.all([
      stage(page).boundingBox(),
      page.locator("#flow").boundingBox(),
    ]);
    expect((film?.y ?? Infinity) + (film?.height ?? 0)).toBeLessThanOrEqual((flow?.y ?? 0) + 1);
  });

  // Reduced motion: nothing pins, every beat's copy is readable, and the stage
  // is one still of the last beat, below the opening copy.
  test("with reduced motion it is one still and all the words", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/");
    await expect(stage(page)).toHaveAttribute("data-beat", "6");
    await expect(stage(page)).toHaveCSS("position", "relative");
    for (const copy of await page.locator("[data-film-copy]").all()) {
      await expect(copy).toBeVisible();
      await expect(copy).toHaveCSS("opacity", "1");
    }
    const opening = await page.locator(".film-opening").boundingBox();
    const still = await stage(page).boundingBox();
    expect(still?.y ?? 0).toBeGreaterThanOrEqual((opening?.y ?? 0) + (opening?.height ?? 0) - 1);
  });

  test("the flow link stays on a phone's first screen", async ({ page, isMobile }) => {
    test.skip(!isMobile, "phones only");
    await page.goto("/");
    const link = await page.locator("[data-explore-flow]").boundingBox();
    expect(link ? link.y + link.height : Infinity).toBeLessThanOrEqual(
      page.viewportSize()?.height ?? 0,
    );
  });
});

test.describe("the #dedupe set piece", () => {
  /** Scroll the dedupe track to `progress` of its pinned range. */
  const scrubTo = (page: Page, progress: number) =>
    page.evaluate((p) => {
      const track = document.querySelector('[data-scene="dedupe"]');
      if (!track) throw new Error("no dedupe scene");
      const box = track.getBoundingClientRect();
      const top = box.top + window.scrollY;
      const start = top - 64;
      const end = top + box.height - window.innerHeight;
      window.scrollTo({ top: Math.round(start + (end - start) * p), behavior: "instant" });
    }, progress);
  const opacity = (page: Page, selector: string) =>
    page
      .locator(`[data-scene="dedupe"] ${selector}`)
      .first()
      .evaluate((node) => Number(getComputedStyle(node).opacity));

  // The reader's scroll is the playhead: at the start the three records are
  // the picture, a third of the way in the evidence is, and at the end only
  // the golden record is left. Read from computed styles, so the timeline,
  // not a class flip, is what is being tested.
  test("scrubs from three records to one golden record", async ({ page }) => {
    await page.goto("/");
    await scrubTo(page, 0);
    await expect.poll(() => opacity(page, ".dedupe-records")).toBeGreaterThan(0.95);
    expect(await opacity(page, ".dedupe-golden")).toBeLessThan(0.05);

    await scrubTo(page, 0.4);
    await expect.poll(() => opacity(page, ".dedupe-evidence")).toBeGreaterThan(0.95);

    await scrubTo(page, 1);
    await expect.poll(() => opacity(page, ".dedupe-golden")).toBeGreaterThan(0.95);
    expect(await opacity(page, ".dedupe-records")).toBeLessThan(0.05);
    // The stage stays pinned under the header while the track passes.
    const stage = await page.getByTestId("scene-dedupe-stage").boundingBox();
    expect(stage && stage.y).toBeGreaterThanOrEqual(63);
  });

  // Without motion the four moments are a storyboard: all visible, nothing
  // animated, nothing pinned. This is also what the baseline and axe see.
  test("with reduced motion it is a static storyboard", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/");
    const scene = page.locator('[data-scene="dedupe"]');
    for (const moment of ["standardize", "match", "review", "reconcile"])
      await expect(scene.locator(`[data-moment="${moment}"]`)).toBeVisible();
    expect(
      await page
        .getByTestId("scene-dedupe-stage")
        .evaluate((stage) => [
          stage.getAnimations({ subtree: true }).length,
          getComputedStyle(stage).position,
        ]),
    ).toEqual([0, "relative"]);
  });

  // The chapter button walks the set piece one beat at a time, and each glide
  // lands on the frame the scene draws for that beat.
  test("the next-chapter button steps through its beats", async ({ page }) => {
    await page.goto("/");
    // Arrive at the dataset chapter the way the button would leave a reader:
    // its top under the header.
    await page.locator("#dataset").evaluate((node) => {
      window.scrollTo({
        top: node.getBoundingClientRect().top + window.scrollY - 64,
        behavior: "instant",
      });
    });
    const next = page.getByTestId("marketing-next-chapter");
    for (const label of ["Dedupe", "Standardize", "Match"]) {
      await expect(next).toHaveAccessibleName(`Next chapter: ${label}`);
      await next.click();
      await expect(next).not.toHaveAccessibleName(`Next chapter: ${label}`);
    }
    // Landed on Match: its card sits in the middle of the band the beats are
    // read in (below the pinned stage on a phone, beside it on a wide screen),
    // and the stage shows that beat's frame, the evidence.
    const offset = await page.locator("#dedupe-match").evaluate((card) => {
      const stage = document
        .querySelector('[data-scene="dedupe"] .scene-stage-column')
        ?.getBoundingClientRect();
      const box = card.getBoundingClientRect();
      const stacked = stage !== undefined && stage.bottom <= box.top + 1;
      const bandTop = stacked ? stage.bottom : 64;
      return Math.abs(box.top + box.height / 2 - (bandTop + window.innerHeight) / 2);
    });
    expect(offset).toBeLessThan(48);
    await expect.poll(() => opacity(page, ".dedupe-evidence")).toBeGreaterThan(0.9);
    await expect(next).toHaveAccessibleName("Next chapter: Review");
  });
});

test.describe("/features/matching", () => {
  const scrubTo = (page: Page, progress: number) =>
    page.evaluate((p) => {
      const track = document.querySelector('[data-scene="matching"]');
      if (!track) throw new Error("no matching scene");
      const box = track.getBoundingClientRect();
      const top = box.top + window.scrollY;
      const start = top - 64;
      const end = top + box.height - window.innerHeight;
      window.scrollTo({ top: Math.round(start + (end - start) * p), behavior: "instant" });
    }, progress);
  const opacity = (page: Page, selector: string) =>
    page
      .locator(`[data-scene="matching"] ${selector}`)
      .first()
      .evaluate((node) => Number(getComputedStyle(node).opacity));

  // Five beats: the rule is up halfway through, and the score is the last
  // frame, with the rule and evidence gone so it has the frame to itself.
  test("scrubs one pair from its values to its decision", async ({ page }) => {
    await page.goto("/features/matching");
    await scrubTo(page, 0);
    expect(await opacity(page, ".match-decision")).toBeLessThan(0.05);
    await scrubTo(page, 0.5);
    await expect.poll(() => opacity(page, ".match-rule")).toBeGreaterThan(0.95);
    await scrubTo(page, 1);
    await expect.poll(() => opacity(page, ".match-decision")).toBeGreaterThan(0.95);
    expect(await opacity(page, ".match-rule")).toBeLessThan(0.05);
  });

  // The poster: what reduced motion, the axe sweep and this baseline see.
  test("matching scene poster visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/features/matching");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await expect(page.getByTestId("scene-matching")).toHaveScreenshot(
      "marketing-matching-scene.png",
    );
  });

  test("with reduced motion the scene is a static storyboard", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/features/matching");
    const scene = page.locator('[data-scene="matching"]');
    for (const moment of ["clean", "rules", "compare", "decide"])
      await expect(scene.locator(`[data-moment="${moment}"]`)).toBeVisible();
    expect(
      await page
        .getByTestId("scene-matching-stage")
        .evaluate((stage) => stage.getAnimations({ subtree: true }).length),
    ).toBe(0);
  });

  // The explorer opens on the scene's pair and moves with the reader's choices,
  // including the case a rule settles whatever the score says.
  test("Try a pair moves the decision, and a rule can overrule the score", async ({ page }) => {
    await page.goto("/features/matching");
    const explorer = page.getByTestId("try-a-pair");
    const verdict = page.getByTestId("try-a-pair-verdict");
    await expect(verdict).toContainText("0.93");
    await expect(verdict).toContainText("a person sees this pair");

    await explorer
      .getByRole("group", { name: "Phone" })
      .getByText("exact", { exact: true })
      .click();
    await expect(verdict).toContainText("join without a person");

    await explorer.getByRole("group", { name: "Address" }).getByText("different").click();
    await expect(verdict).toContainText("a rule no score can override");

    await explorer.getByRole("button", { name: "Back to the Meridian pair" }).click();
    await expect(verdict).toContainText("0.93");
  });

  // #1627: the page opens on the dataset's promise, and the visitor maps a
  // messy file onto it. #1708: the analysis proposes the record id too, and a
  // contacts file dropped on the desk is caught by the grain check. The desk's
  // facts are mapping-model.ts's, held there by a unit test; these hold the
  // interaction to them.
  test.describe("the mapping desk", () => {
    const status = (page: Page) => page.getByTestId("mapping-status");
    const deskHeight = (page: Page) =>
      page.getByTestId("mapping-desk").evaluate((node) => node.getBoundingClientRect().height);

    test("AI analyses with reasons, two catches, and the rows fold into accounts", async ({
      page,
    }) => {
      await page.goto("/features/matching");
      const desk = page.getByTestId("mapping-desk");
      await expect(desk).toContainText("One golden record per account");
      await desk.scrollIntoViewIfNeeded();
      const height = await deskHeight(page);

      await page.getByTestId("mapping-ask-ai").click();
      await expect(status(page)).toContainText(
        "AI filled 6 and suggested Acct ID as the record id: check each before you go on.",
      );
      await expect(status(page)).toContainText("No grain warning.");
      await expect(desk.getByRole("button", { name: /^Record id\b/i })).toHaveAccessibleName(
        /^Record id Acct ID From the statistics:/i,
      );
      await expect(desk.locator(`[data-target="record_id"]`)).toContainText(
        "From the statistics: Every row has a value and 100% of them are distinct",
      );
      await expect(desk.locator('[data-target="domain"]')).toContainText("AI: Values shaped a.a");
      await expect(desk.locator('[data-target="addr_region"]')).toContainText("Left for you.");

      // A second column on a taken attribute is caught, and asked about.
      await desk.getByRole("button", { name: /^DBA\b/ }).click();
      await desk.getByRole("button", { name: /^Company\b/i }).click();
      await expect(status(page)).toContainText("Caught: Company already takes Acct Name");
      await expect(page.getByRole("button", { name: "Keep Acct Name" })).toBeFocused();
      const labels = await new AxeBuilder({ page })
        .include('[data-testid="mapping-desk"]')
        .withRules(["label-content-name-mismatch"])
        .analyze();
      expect(labels.violations).toEqual([]);

      await page.keyboard.press("Enter");
      await expect(desk.getByRole("button", { name: /^Company\b/i })).toHaveAccessibleName(
        /^Company Acct Name/i,
      );

      await desk.getByRole("button", { name: /^St\b/ }).click();
      await desk.getByRole("button", { name: /^Region\b/i }).click();

      // A record id that repeats is caught by the product's own file check,
      // even over the one the analysis suggested.
      await desk.getByRole("button", { name: /^Acct Name\b/ }).click();
      await desk.getByRole("button", { name: /^Record id\b/i }).click();
      await expect(status(page)).toContainText("Caught: Acct Name cannot be the record id.");
      await expect(page.getByTestId("mapping-fold")).toBeDisabled();

      await desk.getByRole("button", { name: /^Acct ID\b/ }).click();
      await desk.getByRole("button", { name: /^Record id\b/i }).click();
      await page.getByTestId("mapping-fold").click();
      await expect(status(page)).toHaveText(
        "8 rows, 4 accounts. Meridian Supply's 3 rows are one account, E-1042.",
      );
      await expect(desk.getByTestId("mapping-account")).toHaveText([
        "E-1042 · 3 rows",
        "E-1187 · 2 rows",
        "E-1312 · 2 rows",
        "E-1190 · 1 row",
      ]);
      const onward = page.getByTestId("mapping-payoff").getByRole("link");
      await expect(onward).toHaveText("How each pair is decided");
      await expect(onward).toHaveAttribute("href", "#scored");
      // Nothing below the desk moved while the visitor worked it.
      expect(await deskHeight(page)).toBe(height);
    });

    test("maps from the keyboard alone", async ({ page }) => {
      await page.goto("/features/matching");
      const desk = page.getByTestId("mapping-desk");
      const web = desk.getByRole("button", { name: /^Web\b/ });
      await web.focus();
      await page.keyboard.press("Enter");
      await expect(web).toHaveAttribute("aria-pressed", "true");
      await page.keyboard.press("Escape");
      await expect(web).toHaveAttribute("aria-pressed", "false");
      await page.keyboard.press("Enter");
      const domain = desk.getByRole("button", { name: /^Domain\b/i });
      for (let step = 0; step < 20; step += 1) {
        if (await domain.evaluate((node) => node === document.activeElement)) break;
        await page.keyboard.press(nextControlKey(page));
      }
      await expect(domain).toBeFocused();
      await expect(domain).toHaveAccessibleDescription("Put Web here.");
      await page.keyboard.press("Enter");
      await expect(status(page)).toContainText("Web → Domain.");
      await expect(web).toHaveAccessibleName("Web → Domain");
      await expect(web).toHaveAccessibleDescription("Goes to Domain.");
      await page.getByRole("button", { name: "Unmap Web from Domain" }).click();
      await expect(web).toHaveAccessibleName("Web");
      await expect(web).toHaveAccessibleDescription("Not mapped.");
    });

    test("drags a column onto an attribute", async ({ page, isMobile }) => {
      test.skip(
        isMobile,
        "a finger scrolls the page; on a phone a column is tapped, then its place",
      );
      await page.goto("/features/matching");
      const desk = page.getByTestId("mapping-desk");
      await desk.scrollIntoViewIfNeeded();
      await desk.locator('[data-column="Web"]').dragTo(desk.locator('[data-target="domain"]'));
      await expect(status(page)).toContainText("Web → Domain.");
      await desk.locator('[data-column="Web"]').dragTo(desk.locator('[data-target="phone"]'));
      await expect(status(page)).toContainText("Web moved from Domain to Phone.");
      await expect(desk.locator(".map-ghost")).toHaveCount(0);
    });

    // #1708: everything in contacts.csv maps by its headers and every id is
    // unique, so only the grain check stands in its way, and it warns rather
    // than blocks. One button drops the other file, so focus never moves.
    test("a contacts file is caught by the grain check, from the keyboard", async ({ page }) => {
      await page.goto("/features/matching");
      const desk = page.getByTestId("mapping-desk");
      await desk.scrollIntoViewIfNeeded();
      const height = await deskHeight(page);
      const grain = page.getByTestId("mapping-grain");
      await expect(grain).toContainText("accounts.csv: no warning.");

      const other = page.getByTestId("mapping-other-file");
      await expect(other).toHaveAccessibleName(/contacts\.csv/);
      await other.focus();
      await page.keyboard.press("Enter");
      await expect(status(page)).toHaveText(
        "contacts.csv dropped on Accounts: its headers map every attribute and contact_id names each row once. The grain check warns that contacts.csv looks finer than one row per account.",
      );
      const warning = page.getByTestId("mapping-grain-warning");
      await expect(warning).toContainText(
        "company (company_name) repeats 6.0 rows per value (24 rows, 4 distinct)",
      );
      await expect(warning).toContainText("person columns first_name, last_name");
      await expect(warning).toContainText("map an export with one row per account");
      await expect(other).toBeFocused();
      await expect(other).toHaveAccessibleName(/accounts\.csv.*Use it instead/);
      expect(await deskHeight(page)).toBe(height);

      // A warning, not a block: the contacts run, and merge people into accounts.
      await page.getByTestId("mapping-fold").click();
      await expect(status(page)).toHaveText(
        "24 rows, 4 accounts: 24 people merged into the companies they work at, as the grain check warned.",
      );
      await expect(desk.getByTestId("mapping-account").first()).toHaveText("E-1042 · 8 people");

      await other.focus();
      await page.keyboard.press("Enter");
      await expect(grain).toContainText("accounts.csv: no warning.");
      await expect(desk.getByRole("button", { name: /^Acct ID\b/ })).toBeVisible();
      expect(await deskHeight(page)).toBe(height);
    });

    test("drags the contacts file onto the desk", async ({ page, isMobile }) => {
      test.skip(isMobile, "a finger scrolls the page; on a phone the file is tapped");
      await page.goto("/features/matching");
      const desk = page.getByTestId("mapping-desk");
      await desk.scrollIntoViewIfNeeded();
      await page.getByTestId("mapping-other-file").dragTo(desk.locator(".map-board"));
      await expect(status(page)).toContainText("contacts.csv dropped on Accounts");
      await expect(desk.locator(".map-ghost")).toHaveCount(0);
    });

    test("plays the usual path for the visitor", async ({ page }) => {
      await page.goto("/features/matching");
      await page.getByTestId("mapping-desk").scrollIntoViewIfNeeded();
      await page.getByRole("button", { name: "Play it for me" }).click();
      await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
      await expect(status(page)).toContainText("8 rows, 4 accounts.", { timeout: 25_000 });
      await expect(page.getByRole("button", { name: "Play it for me" })).toBeVisible();
    });

    // What a reader sees first: the empty desk, the file and its rows.
    test("mapping desk visual baseline @visual", async ({ page }) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.goto("/features/matching");
      await page.addStyleTag({
        content: '[data-testid="marketing-header"] { visibility: hidden; }',
      });
      await expect(page.getByTestId("mapping-desk")).toHaveScreenshot("marketing-mapping-desk.png");
    });

    // The payoff, reached the way a reader reaches it. Reduced motion: no
    // flights, and the count is already 4.
    test("mapping desk folded visual baseline @visual", async ({ page }) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.goto("/features/matching");
      await page.addStyleTag({
        content: '[data-testid="marketing-header"] { visibility: hidden; }',
      });
      const desk = page.getByTestId("mapping-desk");
      await page.getByTestId("mapping-ask-ai").click();
      await expect(status(page)).toContainText("AI filled 6");
      await desk.getByRole("button", { name: /^St\b/ }).click();
      await desk.getByRole("button", { name: /^Region\b/i }).click();
      await page.getByTestId("mapping-fold").click();
      await expect(desk.locator(".map-count strong")).toHaveText("4");
      await expect(desk.locator(".map-ghost")).toHaveCount(0);
      await expect(desk).toHaveScreenshot("marketing-mapping-desk-folded.png");
    });

    // #1708: the grain moment, a contacts file on the Accounts desk.
    test("mapping desk grain warning visual baseline @visual", async ({ page }) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.goto("/features/matching");
      await page.addStyleTag({
        content: '[data-testid="marketing-header"] { visibility: hidden; }',
      });
      const desk = page.getByTestId("mapping-desk");
      await page.getByTestId("mapping-other-file").click();
      await expect(page.getByTestId("mapping-grain-warning")).toBeVisible();
      await expect(desk.locator(".map-ghost")).toHaveCount(0);
      await expect(desk).toHaveScreenshot("marketing-mapping-desk-grain.png");
    });
  });
});

test.describe("/features/review", () => {
  // The visitor makes the close call: a match joins the pair into E-1042, an
  // unmerge splits it back out with a never-match rule, and the history keeps
  // both steps; "Not a match" keeps them apart from the start.
  test("the reviewer matches, unmerges and keeps a correction", async ({ page }) => {
    await page.goto("/features/review");
    const reviewer = page.getByTestId("reviewer");
    const outcome = page.getByTestId("reviewer-outcome");
    await expect(outcome).toContainText("0.93");

    await reviewer.getByRole("button", { name: "Ask AI for a recommendation" }).click();
    await expect(reviewer.getByText("Recommends: same company.")).toBeVisible();

    await reviewer.getByRole("button", { name: "Match", exact: true }).click();
    await expect(outcome).toContainText("E-1042 now holds all three source records");
    await expect(
      reviewer.getByRole("list", { name: "Entities after reconciliation" }),
    ).toContainText("Salesforce · CSV upload · API");

    await reviewer.getByRole("button", { name: "Unmerge the API record" }).click();
    await expect(outcome).toContainText("the correction stays");
    const history = reviewer.getByRole("list", { name: "History" });
    await expect(history.getByRole("listitem")).toHaveCount(2);
    await expect(history).toContainText("never-match rule");

    await reviewer.getByRole("button", { name: "Put the pair back in the queue" }).click();
    await reviewer.getByRole("button", { name: "Not a match" }).click();
    await expect(outcome).toContainText("stay separate, in this run and every one after it");
  });

  // #1628: the dataset's review policy, set by the visitor. Off is the
  // default; Decide resolves the pairs the AI is sure enough about, each
  // credited to it with an Undo, and leaves the rest for a person.
  const desk = (page: Page) => page.getByTestId("policy-desk");
  const pair = (page: Page, id: string) => desk(page).locator(`[data-pair="${id}"]`);
  // Each row holds every label it can carry (invisible, to reserve height), so
  // read the one on show, never the row's whole text.
  const now = (page: Page, id: string) => pair(page, id).locator(".policy-outcome-now");
  const answer = (page: Page, id: string) =>
    pair(page, id).locator('.policy-answer[data-shown="true"]');
  const policyStatus = (page: Page) => page.getByTestId("policy-status");
  const deskHeight = (page: Page) =>
    desk(page).evaluate((node) => node.getBoundingClientRect().height);

  test("the policy decides the sure pairs, and Undo hands one back for good", async ({ page }) => {
    await page.goto("/features/review");
    await desk(page).scrollIntoViewIfNeeded();
    const height = await deskHeight(page);
    await expect(policyStatus(page)).toHaveText(
      "Off, the default: no AI looks at the queue, and 3 pairs wait for a person.",
    );
    await expect(desk(page).getByRole("slider")).toBeDisabled();
    await expect(answer(page, "meridian")).toContainText("No AI answer");

    await desk(page).locator('label[for="policy-mode-decide"]').click();
    await expect(now(page, "meridian")).toHaveText("Decided by AI: same entity");
    await expect(answer(page, "meridian")).toContainText("AI: same entity · 91% sure");
    await expect(now(page, "wrenfield")).toHaveText("Left for a person: under your 90%");
    await expect(now(page, "fennick")).toHaveText("Left for a person: the AI is not sure");
    await expect(page.getByTestId("policy-tally")).toContainText("Decided by AI1");
    await expect(page.getByTestId("policy-api")).toContainText("mode: decide");

    // Undo hands the pair to a person, and keeps the keyboard in its row.
    // (Pressed from the keyboard: WebKit never focuses a clicked button.)
    await pair(page, "meridian").getByRole("button", { name: "Undo" }).focus();
    await page.keyboard.press("Enter");
    await expect(now(page, "meridian")).toHaveText("Undone: back with a person for good");
    await expect(pair(page, "meridian").getByRole("button", { name: "Merge" })).toBeFocused();
    await expect(policyStatus(page)).toContainText("the AI will not decide it again");

    // Lower the floor below Wrenfield's 87%: it is decided too, Meridian is not.
    const slider = desk(page).getByRole("slider");
    await slider.focus();
    for (let i = 0; i < 3; i += 1) await page.keyboard.press("ArrowLeft");
    await expect(slider).toHaveAttribute("aria-valuetext", "87% sure");
    await expect(now(page, "wrenfield")).toHaveText("Decided by AI: different entities");
    await expect(now(page, "meridian")).toHaveText("Undone: back with a person for good");
    await expect(page.getByTestId("policy-api").locator('[data-changed="true"]')).toHaveText([
      "    mode: decide",
      "    min_confidence: 0.87",
    ]);

    // The person decides what is left; Keep separate hands focus to Take back.
    await pair(page, "fennick").getByRole("button", { name: "Keep separate" }).focus();
    await page.keyboard.press("Enter");
    await expect(now(page, "fennick")).toHaveText("You kept them separate");
    await expect(pair(page, "fennick").getByRole("button", { name: "Take back" })).toBeFocused();

    // The organisation's switch outranks the policy.
    await desk(page)
      .getByLabel(/AI is on for your organisation/)
      .uncheck();
    await expect(now(page, "wrenfield")).toHaveText("Waiting for a person");
    await expect(policyStatus(page)).toHaveText(
      "AI is off for your organisation, so no policy runs: 2 pairs wait for a person.",
    );
    await expect(page.getByTestId("policy-api")).toContainText('{ "enabled": false }');

    // Nothing below the desk moved while the visitor worked it.
    expect(await deskHeight(page)).toBe(height);
  });

  // The worked desk, not only the poster the axe sweep sees: a pair decided
  // by AI, one undone, one decided by the person.
  test("the worked policy desk has no serious axe violations", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/features/review");
    await desk(page).locator('label[for="policy-mode-decide"]').click();
    await desk(page).getByRole("slider").fill("87");
    await pair(page, "meridian").getByRole("button", { name: "Undo" }).click();
    await pair(page, "fennick").getByRole("button", { name: "Keep separate" }).click();
    await expect(now(page, "wrenfield")).toHaveText("Decided by AI: different entities");
    await expect(now(page, "meridian")).toHaveText("Undone: back with a person for good");
    await expect(now(page, "fennick")).toHaveText("You kept them separate");
    const result = await new AxeBuilder({ page })
      .include('[data-testid="policy-desk"]')
      .withTags(["wcag2a", "wcag2aa"])
      .analyze();
    expect(
      result.violations.filter((v) => v.impact === "serious" || v.impact === "critical"),
    ).toEqual([]);
  });

  test("the policy is set from the keyboard", async ({ page }) => {
    await page.goto("/features/review");
    const off = desk(page).getByRole("radio", { name: "Off" });
    await off.focus();
    await page.keyboard.press("ArrowRight");
    await expect(desk(page).getByRole("radio", { name: "Recommend" })).toBeChecked();
    await expect(now(page, "meridian")).toHaveText("Waiting for a person, with the AI's answer");
    await page.keyboard.press("ArrowRight");
    await expect(desk(page).getByRole("radio", { name: "Decide" })).toBeChecked();
    await expect(now(page, "meridian")).toHaveText("Decided by AI: same entity");
    await desk(page).getByRole("slider").focus();
    await page.keyboard.press("End");
    await expect(policyStatus(page)).toHaveText(
      "Decide at 99% sure or more: after a run, AI decides 0 pairs, and 3 pairs wait for a person with its answer.",
    );
    await desk(page).getByRole("button", { name: "Back to the default" }).click();
    await expect(desk(page).getByRole("radio", { name: "Off" })).toBeChecked();
  });

  // The poster: the default, off, as reduced motion, no JavaScript and the
  // axe sweep all see it.
  test("policy desk visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/features/review");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await expect(desk(page)).toHaveScreenshot("marketing-policy-desk.png");
  });

  // Decide at the default floor: one pair decided, two left with the answer.
  test("policy desk deciding visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/features/review");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await desk(page).locator('label[for="policy-mode-decide"]').click();
    await expect(now(page, "meridian")).toHaveText("Decided by AI: same entity");
    await expect(desk(page)).toHaveScreenshot("marketing-policy-desk-deciding.png");
  });
});

test.describe("/features/golden-records", () => {
  const golden = (page: Page, field: string) =>
    page.getByTestId("rules-desk").locator(`.rules-golden [data-field="${field}"] dd`);
  const status = (page: Page) => page.getByTestId("rules-status");
  const deskHeight = (page: Page) =>
    page.getByTestId("rules-desk").evaluate((node) => node.getBoundingClientRect().height);

  // #1630: the visitor sets a rule per field and the record rebuilds from
  // meridian.ts; the API panel writes the same choice as configuration.
  test("a rule per field rebuilds the record, and the API call follows", async ({ page }) => {
    await page.goto("/features/golden-records");
    const desk = page.getByTestId("rules-desk");
    await desk.scrollIntoViewIfNeeded();
    const height = await deskHeight(page);
    await expect(golden(page, "Phone")).toContainText("+1 415 555 0142");

    await desk.getByRole("group", { name: "Phone" }).getByText("Most recent").click();
    await expect(golden(page, "Phone")).toContainText("+1 415 555 0199");
    await expect(golden(page, "Phone")).toContainText("from API · the most recent value");
    await expect(status(page)).toHaveText(
      "Phone: the most recent value. Phone is now +1 415 555 0199, from API.",
    );
    const api = page.getByTestId("rules-api");
    await expect(api).toContainText("phone_e164: [recency, source_priority]");
    await expect(api.locator('[data-changed="true"]')).toHaveText([
      "phone_e164: [recency, source_priority]",
    ]);
    // Nothing below the desk moved while the visitor worked it.
    expect(await deskHeight(page)).toBe(height);
  });

  test("the trust order moves from the keyboard, and a tie falls to it", async ({ page }) => {
    await page.goto("/features/golden-records");
    const desk = page.getByTestId("rules-desk");
    const up = desk.getByRole("button", { name: "Trust API more" });
    await up.focus();
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await expect(desk.locator(".rules-source").first()).toContainText("API");
    // Name follows the source trusted most: now the API's spelling.
    await expect(golden(page, "Name")).toContainText("Meridian Supply Co");
    const lines = page.getByTestId("rules-api").locator(".rules-api-line");
    await expect(lines.nth(6)).toHaveText(/^\s*api:$/);
    await expect(lines.nth(7)).toHaveText(/priority_rank: 1$/);

    // Every source holds the same name once cleaned, so trust decides.
    await desk.getByRole("group", { name: "Name" }).getByText("Most common").click();
    await expect(golden(page, "Name")).toContainText("the most common value, tie to trust");

    // The trace explains the visitor's own choices.
    const trace = page.getByTestId("marketing-provenance");
    await trace.getByRole("button", { name: "Name" }).click();
    await expect(trace).toContainText(
      "All three hold the same name once cleaned, so the tie goes to the source you trust most: API.",
    );

    await desk.getByRole("button", { name: "Back to the page's rules" }).click();
    await expect(golden(page, "Name")).toContainText("from Salesforce");
    await expect(desk.locator(".rules-source").first()).toContainText("Salesforce");
  });

  test("drags a source up the trust order", async ({ page, isMobile }) => {
    test.skip(isMobile, "a finger scrolls the page; on a phone the arrows reorder");
    await page.goto("/features/golden-records");
    const desk = page.getByTestId("rules-desk");
    await desk.scrollIntoViewIfNeeded();
    await desk
      .locator('[data-source="api"] .rules-source-name')
      .dragTo(desk.locator('[data-source="salesforce"]'), { targetPosition: { x: 60, y: 4 } });
    await expect(desk.locator(".rules-source").first()).toContainText("API");
    await expect(golden(page, "Name")).toContainText("Meridian Supply Co");
  });

  // #1709: the suggestion arrives as a diff, each part accepted on its own
  // from the keyboard, and the record and the config follow each acceptance.
  test("Suggest with AI is a diff, accepted part by part", async ({ page }) => {
    await page.goto("/features/golden-records");
    const desk = page.getByTestId("rules-desk");
    await desk.scrollIntoViewIfNeeded();
    const height = await deskHeight(page);
    const api = page.getByTestId("rules-api");
    await expect(api.getByTestId("rules-api-suggest")).toHaveText(
      "POST /v1/orgs/{org}/datasets/accounts/survivorship/suggest",
    );
    await expect(golden(page, "Domain")).toContainText("meridian-supply.example");

    await page.getByTestId("rules-suggest-ask").click();
    await expect(status(page)).toHaveText(
      "Suggested from the statistics: a rule for Domain and a trust order, each with its reason. Accept any part; nothing is published.",
    );
    const domain = page.getByTestId("rules-suggest-domain");
    await expect(domain).toContainText("Now recency › source_priority");
    await expect(domain).toContainText("Suggested source_priority › recency");
    await expect(domain).toContainText("the most recent record carries it only 34%");
    const order = page.getByTestId("rules-suggest-trust");
    await expect(order.locator("li")).toHaveText([
      "1. salesforce",
      "2. csv_upload (now 3)",
      "3. api (now 2)",
    ]);
    expect(await deskHeight(page)).toBe(height);

    // The domain part alone: the record changes, the trust order does not.
    const accept = page.getByRole("button", { name: "Accept the suggestion for Domain" });
    await accept.focus();
    await page.keyboard.press("Enter");
    await expect(status(page)).toHaveText(
      "Accepted for Domain: Trusted source, then Most recent. Domain is now meridiansupply.example, from Salesforce.",
    );
    await expect(golden(page, "Domain")).toContainText("meridiansupply.example");
    await expect(golden(page, "Domain")).toContainText(
      "from Salesforce · the source you trust most",
    );
    await expect(domain).toContainText("In your draft");
    await expect(desk.locator(".rules-source").nth(1)).toContainText("API");
    await expect(api.locator('[data-changed="true"]')).toHaveText([
      "domain: [source_priority, recency]",
    ]);

    // Then the trust order, on its own.
    await page.getByRole("button", { name: "Accept the suggested trust order" }).click();
    await expect(status(page)).toHaveText(
      "Accepted the trust order: Salesforce, CSV upload, API. The golden record is unchanged.",
    );
    await expect(desk.locator(".rules-source")).toHaveText([/Salesforce/, /CSV upload/, /API/]);
    await expect(order).toContainText("In your draft");
    expect(await deskHeight(page)).toBe(height);

    // Asked again, over the draft as it now is, there is nothing to change.
    await page.getByTestId("rules-suggest-ask").click();
    await expect(page.getByTestId("rules-suggest-field-none")).toBeVisible();
    await expect(page.getByTestId("rules-suggest-trust-none")).toBeVisible();
    expect(await deskHeight(page)).toBe(height);
  });

  // The poster: the page's own rules, what reduced motion, no JavaScript and
  // the axe sweep all see.
  test("rule desk visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/features/golden-records");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await expect(page.getByTestId("rules-desk")).toHaveScreenshot("marketing-rules-desk.png");
  });

  // #1709: the suggestion as it arrives, before any part is accepted.
  test("rule desk suggestion visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/features/golden-records");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await page.getByTestId("rules-suggest-ask").click();
    await expect(page.getByTestId("rules-suggest-trust")).toBeVisible();
    await expect(page.getByTestId("rules-desk")).toHaveScreenshot(
      "marketing-rules-desk-suggested.png",
    );
  });

  // The trace explorer names every source holding a value: two for the phone.
  test("the field trace names the sources behind a value", async ({ page }) => {
    await page.goto("/features/golden-records");
    const trace = page.getByTestId("marketing-provenance");
    await trace.getByRole("button", { name: "Phone" }).click();
    const result = page.getByTestId("provenance-result");
    await expect(result).toContainText("+1 415 555 0142");
    await expect(result).toContainText("Salesforce, CSV upload");
    await expect(result).toContainText("the most common value");
  });

  // The way back out plays as it scrolls into view and ends with every
  // destination and event on screen.
  test("the way back out arrives as it scrolls into view", async ({ page }) => {
    await page.goto("/features/golden-records");
    const figure = page.getByTestId("way-back");
    const shown = () =>
      figure.evaluate((node) =>
        [...node.querySelectorAll(".way-back-destinations li, .way-back-events span")].map((item) =>
          Number(getComputedStyle(item).opacity),
        ),
      );
    expect(Math.max(...(await shown()))).toBeLessThan(0.05);
    await figure.evaluate((node) => {
      node.scrollIntoView({ block: "center" });
    });
    await expect.poll(async () => Math.min(...(await shown()))).toBeGreaterThan(0.95);
  });
});

test.describe("/features/data-prep", () => {
  // #1629: a column's profile and findings, rules from the profile, the
  // visitor and AI, and every sample value through each rule and the stage.
  const desk = (page: Page) => page.getByTestId("prep-desk");
  const status = (page: Page) => page.getByTestId("prep-status");
  const field = (page: Page, key: string) => desk(page).locator(`label[for="prep-field-${key}"]`);
  // The standardized value on the row whose value as delivered is `raw`.
  const standardized = (page: Page, raw: string) =>
    desk(page)
      .getByTestId("prep-table")
      .locator("tbody tr")
      .filter({
        has: page.locator("td.prep-raw", {
          hasText: new RegExp(`^${raw.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}$`),
        }),
      })
      .getByTestId("prep-standardized");
  const deskHeight = (page: Page) =>
    desk(page).evaluate((node) => node.getBoundingClientRect().height);

  test("a finding's rule, a rule of your own and AI's each change what is compared", async ({
    page,
  }) => {
    await page.goto("/features/data-prep");
    await desk(page).scrollIntoViewIfNeeded();
    const height = await deskHeight(page);
    await expect(status(page)).toHaveText(
      "Company, mapped from Account Name. No rules on Company yet, so each value is standardized as delivered: the 10 read 8 ways.",
    );
    await expect(desk(page).locator('[data-code="P004"]').first()).toContainText("Not provided");
    await expect(standardized(page, "Not provided")).toHaveText("not provided");

    // The profile's P004 offers its rule: the placeholder stops being a name.
    await desk(page).getByRole("button", { name: "Blank the placeholder values" }).click();
    await expect(standardized(page, "Not provided")).toHaveText("—");
    await expect(standardized(page, "Not provided")).toHaveAttribute("data-moved", "true");
    await expect(status(page)).toContainText("1 now standardizes to blank: no longer a name.");
    await expect(
      desk(page).getByRole("button", { name: "Blank the placeholder values" }),
    ).toBeDisabled();

    // A rule of the visitor's own: the add form opens on the extension rule.
    await field(page, "phone").click();
    await expect(standardized(page, "(415) 555-0142 ext. 12")).toHaveText("—");
    await desk(page).getByRole("button", { name: "Add", exact: true }).click();
    await expect(standardized(page, "(415) 555-0142 ext. 12")).toHaveText("+14155550142");
    await expect(standardized(page, "206-555-0118 x31")).toHaveText("+12065550118");
    await expect(status(page)).toContainText(
      "2 that standardized to blank now read as phone numbers.",
    );
    await expect(page.getByTestId("prep-api")).toContainText('"attribute": "phone"');
    await expect(page.getByTestId("prep-api")).toContainText("op: regex_replace");

    // AI is sent shapes, never values, and proposes one rule for the street.
    await field(page, "addr_street").click();
    const ai = page.getByTestId("prep-ai");
    await expect(ai.locator('.prep-cell[data-shown="true"]').first()).toContainText('"9 a a."');
    await expect(ai.locator('.prep-cell[data-shown="true"]').first()).not.toContainText("Mercer");
    await page.getByTestId("prep-ask").click();
    await expect(ai.getByRole("button", { name: "Add to Street" })).toBeVisible();
    await ai.getByRole("button", { name: "Add to Street" }).click();
    await expect(standardized(page, "18 Mercer St.")).toHaveText("18 mercer st");
    await expect(status(page)).toContainText("Standardized, the 10 read 6 ways instead of 8.");

    // Nothing below the desk moved while the visitor worked it.
    expect(await deskHeight(page)).toBe(height);
  });

  test("works from the keyboard: a field by arrows, a rule added, moved and removed", async ({
    page,
  }) => {
    await page.goto("/features/data-prep");
    await desk(page).getByRole("radio", { name: "Company" }).focus();
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowRight");
    await expect(desk(page).getByRole("radio", { name: "Street" })).toBeChecked();
    // The street's form opens on "Avenue" → "Ave".
    await desk(page).getByRole("button", { name: "Add", exact: true }).focus();
    await page.keyboard.press("Enter");
    await expect(standardized(page, "400 Alder Avenue, Suite 2")).toHaveText(
      "400 alder ave, suite 2",
    );
    await desk(page).getByRole("combobox").selectOption("strip");
    await desk(page).getByRole("button", { name: "Add", exact: true }).focus();
    await page.keyboard.press("Enter");
    const rules = desk(page).getByRole("list", { name: "Cleanup rules for Street" });
    await expect(rules.locator(".prep-rule-text")).toHaveText(["“Avenue” → “Ave”", "remove “.”"]);

    // Moving a rule keeps the keyboard on it.
    await rules.getByRole("button", { name: "Move rule 2, remove “.”, earlier" }).focus();
    await page.keyboard.press("Enter");
    await expect(rules.locator(".prep-rule-text")).toHaveText(["remove “.”", "“Avenue” → “Ave”"]);
    await expect(
      rules.getByRole("button", { name: "Move rule 1, remove “.”, later" }),
    ).toBeFocused();

    // Removing one hands the keyboard to the next.
    await rules.getByRole("button", { name: "Remove rule 1, remove “.”" }).focus();
    await page.keyboard.press("Enter");
    await expect(rules.locator(".prep-rule-text")).toHaveText(["“Avenue” → “Ave”"]);
    await expect(
      rules.getByRole("button", { name: "Remove rule 1, “Avenue” → “Ave”" }),
    ).toBeFocused();

    // A pattern RE2 would refuse is caught at the form, in words.
    await desk(page).getByRole("combobox").selectOption("regex_replace");
    await desk(page).getByRole("textbox", { name: "Pattern" }).fill("(?=Suite)");
    await desk(page).getByRole("button", { name: "Add", exact: true }).click();
    await expect(desk(page).getByRole("alert")).toContainText("look-around");
  });

  test("plays the usual path for the visitor", async ({ page }) => {
    await page.goto("/features/data-prep");
    await desk(page).scrollIntoViewIfNeeded();
    await page.getByTestId("prep-play").click();
    await expect(page.getByTestId("prep-play")).toHaveText("Stop");
    await expect(status(page)).toHaveText(
      "Added a rule to Street: Replace text. 2 rules on Street change 3 of the 10 values. Standardized, the 10 read 5 ways instead of 8.",
      { timeout: 20_000 },
    );
    await expect(page.getByTestId("prep-play")).toHaveText("Play it for me");
    await expect(desk(page).getByRole("radio", { name: "Street" })).toBeChecked();
  });

  test("with reduced motion, Play lands on the payoff at once", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/features/data-prep");
    await page.getByTestId("prep-play").click();
    await expect(status(page)).toContainText("the 10 read 5 ways instead of 8");
    await expect(standardized(page, "400 Alder Avenue, Suite 2")).toHaveText(
      "400 alder ave, suite 2",
    );
  });

  // The worked desk, not only the poster the axe sweep sees.
  test("the worked prep desk has no serious axe violations", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/features/data-prep");
    await page.getByTestId("prep-play").click();
    await expect(status(page)).toContainText("the 10 read 5 ways instead of 8");
    const result = await new AxeBuilder({ page })
      .include('[data-testid="prep-desk"]')
      .withTags(["wcag2a", "wcag2aa"])
      .analyze();
    expect(
      result.violations.filter((v) => v.impact === "serious" || v.impact === "critical"),
    ).toEqual([]);
  });

  // The poster: the file as delivered, as no JavaScript and the sweep see it.
  test("prep desk visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/features/data-prep");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await expect(desk(page)).toHaveScreenshot("marketing-prep-desk.png");
  });

  // The usual path played: three fields cleaned, the street on screen.
  test("prep desk worked visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/features/data-prep");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await page.getByTestId("prep-play").click();
    await expect(status(page)).toContainText("the 10 read 5 ways instead of 8");
    await expect(desk(page)).toHaveScreenshot("marketing-prep-desk-worked.png");
  });
});

test.describe("/product", () => {
  const scrubTo = (page: Page, progress: number) =>
    page.evaluate((p) => {
      const track = document.querySelector('[data-scene="workflow"]');
      if (!track) throw new Error("no workflow scene");
      const box = track.getBoundingClientRect();
      const top = box.top + window.scrollY;
      const start = top - 64;
      const end = top + box.height - window.innerHeight;
      window.scrollTo({ top: Math.round(start + (end - start) * p), behavior: "instant" });
    }, progress);
  const opacity = (page: Page, selector: string) =>
    page
      .locator(`[data-scene="workflow"] ${selector}`)
      .first()
      .evaluate((node) => Number(getComputedStyle(node).opacity));
  const panel = (step: number) => `.flow-panel[data-step="${String(step)}"]`;

  // The seven steps are the beats, and the window shows one step at a time:
  // the dataset first, the rules at the midpoint, the record going back out
  // at the end.
  test("the workflow window shows one step per beat", async ({ page }) => {
    await page.goto("/product");
    await expect(page.locator('[data-scene="workflow"] .scene-beat')).toHaveCount(7);

    await scrubTo(page, 0);
    await expect.poll(() => opacity(page, panel(0))).toBeGreaterThan(0.95);
    expect(await opacity(page, panel(6))).toBeLessThan(0.05);

    await scrubTo(page, 0.5);
    await expect.poll(() => opacity(page, panel(3))).toBeGreaterThan(0.95);
    for (const step of [0, 2, 4, 6]) expect(await opacity(page, panel(step))).toBeLessThan(0.05);

    await scrubTo(page, 1);
    await expect.poll(() => opacity(page, panel(6))).toBeGreaterThan(0.95);
    expect(await opacity(page, panel(5))).toBeLessThan(0.05);
  });

  // On a wide stage a rail frames the current step and checks off the
  // finished ones, so the window never reads as empty between cuts.
  test("the step rail follows the window", async ({ page, isMobile }) => {
    test.skip(isMobile, "a phone's stage is too narrow for the rail; each panel's title names it");
    await page.goto("/product");
    const marker = page.locator('[data-scene="workflow"] .flow-rail-marker');
    await expect(marker).toBeVisible();
    const row = () =>
      marker.evaluate(
        (node) =>
          new DOMMatrixReadOnly(getComputedStyle(node).transform).m42 /
          node.getBoundingClientRect().height,
      );
    const check = (step: number) =>
      opacity(page, `.flow-rail li[data-step="${String(step)}"] .flow-rail-check`);

    await scrubTo(page, 0);
    await expect.poll(row).toBeCloseTo(0, 1);
    expect(await check(0)).toBeLessThan(0.05);

    await scrubTo(page, 0.5);
    await expect.poll(row).toBeCloseTo(3, 1);
    expect(await check(2)).toBeGreaterThan(0.95);
    expect(await check(3)).toBeLessThan(0.05);

    await scrubTo(page, 1);
    await expect.poll(row).toBeCloseTo(6, 1);
    expect(await check(5)).toBeGreaterThan(0.95);
  });

  test("with reduced motion the workflow is a static storyboard", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/product");
    const scene = page.locator('[data-scene="workflow"]');
    for (const moment of ["dataset", "sources", "mapping", "rules", "run", "review", "out"])
      await expect(scene.locator(`[data-moment="${moment}"]`)).toBeVisible();
    await expect(scene.locator(".flow-rail")).toBeHidden();
    expect(
      await page
        .getByTestId("scene-workflow-stage")
        .evaluate((stage) => stage.getAnimations({ subtree: true }).length),
    ).toBe(0);
  });

  test("workflow scene poster visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/product");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await expect(page.getByTestId("scene-workflow")).toHaveScreenshot(
      "marketing-workflow-scene.png",
    );
  });

  // The problem figure deals one company's three records out from under the
  // middle one. Mid-deal, every record is already opaque, so no record's text
  // shows through another's; by the time the figure is centred, all three
  // are at rest.
  test("the problem figure deals three records out, never translucent", async ({ page }) => {
    await page.goto("/product");
    const figure = page.getByTestId("split-figure");
    const records = () =>
      figure.evaluate((node) =>
        [...node.querySelectorAll(".split-record")].map((record) => {
          const style = getComputedStyle(record);
          const matrix = new DOMMatrixReadOnly(style.transform);
          return {
            opacity: Number(style.opacity),
            moved: Math.hypot(matrix.m41, matrix.m42),
          };
        }),
      );
    await figure.evaluate((node) => {
      const top = node.getBoundingClientRect().top + window.scrollY;
      const span = window.innerHeight + node.getBoundingClientRect().height;
      window.scrollTo({
        top: Math.round(top - window.innerHeight + 0.3 * span),
        behavior: "instant",
      });
    });
    // Wait for the mid-deal frame itself: the middle record arrived, record 0
    // still displaced. Below the fold the records start in their before-state,
    // displaced too, so displacement alone passed on a frame the timeline had
    // not reached yet (WebKit, about one run in two in CI's shard).
    await expect
      .poll(async () => {
        const [first, middle] = await records();
        return Boolean(
          first && middle && middle.opacity === 1 && middle.moved < 0.5 && first.moved > 20,
        );
      })
      .toBe(true);
    for (const record of await records()) expect(record.opacity).toBe(1);

    await figure.evaluate((node) => {
      node.scrollIntoView({ block: "center" });
    });
    await expect
      .poll(async () => Math.max(...(await records()).map((r) => r.moved)))
      .toBeLessThan(0.5);
  });
});

test.describe("/integrations", () => {
  const scrubTo = (page: Page, progress: number) =>
    page.evaluate((p) => {
      const track = document.querySelector('[data-scene="round-trip"]');
      if (!track) throw new Error("no round-trip scene");
      const box = track.getBoundingClientRect();
      const top = box.top + window.scrollY;
      const start = top - 64;
      const end = top + box.height - window.innerHeight;
      window.scrollTo({ top: Math.round(start + (end - start) * p), behavior: "instant" });
    }, progress);
  const opacity = (page: Page, selector: string) =>
    page
      .locator(`[data-scene="round-trip"] ${selector}`)
      .first()
      .evaluate((node) => Number(getComputedStyle(node).opacity));

  // The round trip builds up a beat at a time: the ways in from the first
  // frame, the core by the second beat, the ways out by the third, the
  // Salesforce loop last.
  test("the round trip arrives one beat at a time", async ({ page }) => {
    await page.goto("/integrations");
    await expect(page.locator('[data-scene="round-trip"] .scene-beat')).toHaveCount(4);

    await scrubTo(page, 0);
    await expect.poll(() => opacity(page, ".trip-in li")).toBeGreaterThan(0.95);
    expect(await opacity(page, ".trip-core")).toBeLessThan(0.05);
    expect(await opacity(page, ".trip-out li")).toBeLessThan(0.05);

    await scrubTo(page, 2 / 3);
    await expect.poll(() => opacity(page, '.trip-out li[data-index="3"]')).toBeGreaterThan(0.95);
    expect(await opacity(page, ".trip-core")).toBeGreaterThan(0.95);
    expect(await opacity(page, ".trip-loop")).toBeLessThan(0.05);

    await scrubTo(page, 1);
    await expect.poll(() => opacity(page, ".trip-loop")).toBeGreaterThan(0.95);
  });

  test("with reduced motion the round trip is a static storyboard", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/integrations");
    const scene = page.locator('[data-scene="round-trip"]');
    for (const moment of ["in", "contract", "out", "round-trip"])
      await expect(scene.locator(`[data-moment="${moment}"]`)).toBeVisible();
    expect(
      await page
        .getByTestId("scene-round-trip-stage")
        .evaluate((stage) => stage.getAnimations({ subtree: true }).length),
    ).toBe(0);
  });

  test("round-trip scene poster visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/integrations");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden; }',
    });
    await expect(page.getByTestId("scene-round-trip")).toHaveScreenshot(
      "marketing-round-trip-scene.png",
    );
  });
});

test.describe("/docs walkthrough", () => {
  const scrubTo = (page: Page, progress: number) =>
    page.evaluate((p) => {
      const track = document.querySelector('[data-scene="api-storyboard"]');
      if (!track) throw new Error("no walkthrough scene");
      const box = track.getBoundingClientRect();
      const top = box.top + window.scrollY;
      const start = top - 64;
      const end = top + box.height - window.innerHeight;
      window.scrollTo({ top: Math.round(start + (end - start) * p), behavior: "instant" });
    }, progress);
  const answered = (page: Page, exchange: number) =>
    page
      .locator(
        `[data-scene="api-storyboard"] .sb-exchange[data-ex="${String(exchange)}"] .sb-response`,
      )
      .evaluate((node) => Number(getComputedStyle(node).opacity));
  // How much of a request is typed: its cover has moved that share of its width.
  const typed = (page: Page, exchange: number) =>
    page
      .locator(
        `[data-scene="api-storyboard"] .sb-exchange[data-ex="${String(exchange)}"] .sb-cover`,
      )
      .evaluate(
        (node) =>
          new DOMMatrixReadOnly(getComputedStyle(node).transform).m41 /
          node.getBoundingClientRect().width,
      );

  // One call after another: each beat's calls are typed and answered by its
  // centre, and the next beat's are not started.
  test("types one call after another, answered by each beat's centre", async ({ page }) => {
    await page.goto("/docs");
    await expect(page.locator('[data-scene="api-storyboard"] .scene-beat')).toHaveCount(6);

    await scrubTo(page, 0);
    await expect.poll(() => answered(page, 0)).toBeGreaterThan(0.95);
    expect(await answered(page, 1)).toBeLessThan(0.05);
    expect(await typed(page, 1)).toBeLessThan(0.05);

    await scrubTo(page, 0.4);
    await expect.poll(() => answered(page, 2)).toBeGreaterThan(0.95);
    expect(await typed(page, 2)).toBeGreaterThan(0.95);
    expect(await typed(page, 3)).toBeLessThan(0.05);

    await scrubTo(page, 1);
    await expect.poll(() => answered(page, 8)).toBeGreaterThan(0.95);
    const scrolled = await page
      .locator('[data-scene="api-storyboard"] .sb-transcript')
      .evaluate((node) => new DOMMatrixReadOnly(getComputedStyle(node).transform).m42);
    expect(scrolled).toBeLessThan(0);
  });

  // Each value a response returns is outlined again where the next call uses
  // it: the key in the header, then the name, version, job and entity in the
  // path.
  test("outlines each value where it is returned and where it is used", async ({ page }) => {
    await page.goto("/docs");
    const marks = await page
      .locator('[data-scene="api-storyboard"] .sb-carry')
      .evaluateAll((nodes) => nodes.map((node) => node.textContent.replaceAll('"', "")));
    expect(marks).toHaveLength(10);
    for (let index = 0; index < marks.length; index += 2) {
      expect(marks[index + 1], `carry ${String(index / 2)}`).toBe(marks[index]);
    }
  });

  test("with reduced motion the walkthrough is a static transcript", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/docs");
    const exchanges = page.locator('[data-scene="api-storyboard"] .sb-exchange');
    await expect(exchanges).toHaveCount(9);
    for (const exchange of await exchanges.all()) await expect(exchange).toBeVisible();
    expect(
      await page
        .getByTestId("scene-api-storyboard-stage")
        .evaluate((stage) => stage.getAnimations({ subtree: true }).length),
    ).toBe(0);
  });

  test("walkthrough poster visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/docs");
    // /docs hydrates a large tree after `load`; let WebKit's frame clock
    // recover before the screenshot's own stability wait starts (#1281).
    await framesSettled(page);
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden !important; }',
    });
    await expect(page.getByTestId("scene-api-storyboard")).toHaveScreenshot(
      "marketing-api-storyboard.png",
    );
  });
});

test.describe("/pricing", () => {
  test.beforeEach(async ({ page }) => mockPricing(page));
  const share = (page: Page, selector: string) =>
    page
      .locator(selector)
      .first()
      .evaluate((node) => {
        const style = getComputedStyle(node);
        const track = node.parentElement?.getBoundingClientRect().width ?? 0;
        return {
          scale: new DOMMatrixReadOnly(style.transform).a,
          fullWidth: Math.abs(node.getBoundingClientRect().width / (track || 1)),
          layoutWidth: Number.parseFloat(style.width) / (track || 1),
        };
      });

  // A bar is the track's full width, scaled to its share, so an input change
  // eases it by transform instead of resizing it.
  test("the bars scale to their share, never resize", async ({ page }) => {
    await page.goto("/pricing");
    const bar = '[data-testid="pricing-option-monthly"] .pricing-bar';
    await expect.poll(async () => (await share(page, bar)).scale).toBeCloseTo(1, 2);
    expect((await share(page, bar)).layoutWidth).toBeCloseTo(1, 2);
    const cheapest = '[data-testid="pricing-option-threeYear"] .pricing-bar';
    await expect.poll(async () => (await share(page, cheapest)).scale).toBeLessThan(1);
    expect((await share(page, cheapest)).layoutWidth).toBeCloseTo(1, 2);
  });

  // The headline price rolls through the kit's Roll and settles on the new
  // figure; screen readers get the plain value at once.
  test("the headline price rolls to its new value", async ({ page }) => {
    await page.goto("/pricing");
    const headline = page.locator(".pricing-list-price strong");
    await expect(headline.locator(".ss-roll")).toHaveCount(1);
    const records = page.getByTestId("pricing-records");
    await records.fill("200,000");
    await expect(headline.locator(".sr-only")).toHaveText("$1,875");
    await expect(headline.locator("[aria-hidden='true']")).toHaveText("$1,875");
  });

  // The figure sits in the first screen, so it plays itself once when first
  // seen and Replay runs it again: three systems' bars start stacked and
  // finish end to end in one bar, with the total above and the marker on its
  // tier.
  test("the systems' records slide into one total on one tier", async ({ page }) => {
    await page.goto("/pricing");
    const figure = page.getByTestId("records-pool");
    const state = () =>
      figure.evaluate((node) => ({
        moved: [...node.querySelectorAll(".pool-seg")].map((seg) => {
          const matrix = new DOMMatrixReadOnly(getComputedStyle(seg).transform);
          return Math.hypot(matrix.m41, matrix.m42);
        }),
        total: Number(getComputedStyle(node.querySelector(".pool-total") as Element).opacity),
      }));
    // The whole end state at once: the bars rest at about 1.45s but the total
    // fades in until about 1.73s, so reading it the moment the bars stop
    // caught it at 0.40 once the figure was held until seen (#1284).
    const settled = async () => {
      const now = await state();
      return Math.max(...now.moved) < 0.5 && now.total > 0.95;
    };
    await figure.scrollIntoViewIfNeeded();
    await expect.poll(settled).toBe(true);
    await expect(figure.locator('.pool-tiers li[data-on="true"]')).toHaveText("Professional");

    await page.getByTestId("records-pool-stage-replay").click();
    await expect
      .poll(async () => Math.min(...(await state()).moved.slice(0, 2)))
      .toBeGreaterThan(20);
    await expect.poll(settled).toBe(true);
  });

  test("with reduced motion the figure is its finished picture", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/pricing");
    const figure = page.getByTestId("records-pool");
    expect(await figure.evaluate((node) => node.getAnimations({ subtree: true }).length)).toBe(0);
    await expect(figure.locator(".pool-total")).toBeVisible();
  });

  test("records figure poster visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/pricing");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden !important; }',
    });
    await expect(page.getByTestId("records-pool")).toHaveScreenshot("marketing-records-pool.png");
  });
});

test.describe("solutions, role, industry and /about scenes", () => {
  const golden = (page: Page) =>
    page
      .getByTestId("resolution-figure")
      .locator(".resolve-golden")
      .evaluate((node) => Number(getComputedStyle(node).opacity));

  // Under each page intro, in the first screen: it plays itself once when
  // seen, and Replay runs it again, from the three records alone to the one
  // they resolve into.
  test("three records resolve into one, and Replay runs it again", async ({ page }) => {
    await page.goto("/solutions/industries/manufacturing");
    const figure = page.getByTestId("resolution-figure");
    await figure.scrollIntoViewIfNeeded();
    await expect.poll(() => golden(page)).toBeGreaterThan(0.95);
    await expect(figure.locator(".resolve-golden")).toContainText("Kestrel Fasteners");
    await page.getByTestId("resolve-manufacturing-stage-replay").click();
    await expect.poll(() => golden(page)).toBeLessThan(0.05);
    await expect.poll(() => golden(page)).toBeGreaterThan(0.95);
  });

  test("with reduced motion every scene is its finished picture", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    for (const path of ["/solutions", "/about", "/solutions/roles/marketing"]) {
      await page.goto(path);
      const figure = page.getByTestId("resolution-figure");
      await expect(figure.locator(".resolve-golden")).toBeVisible();
      expect(
        await figure.evaluate((node) => node.getAnimations({ subtree: true }).length),
        path,
      ).toBe(0);
    }
  });

  test("resolution figure poster visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/solutions/industries/manufacturing");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden !important; }',
    });
    await expect(page.getByTestId("resolution-figure")).toHaveScreenshot(
      "marketing-resolution-figure.png",
    );
  });
});

test.describe("the nav", () => {
  const scaleIns = (page: Page, testId: string) =>
    page
      .getByTestId(testId)
      .evaluate(
        (node) =>
          node
            .getAnimations()
            .filter(
              (animation) =>
                animation instanceof CSSAnimation && animation.animationName === "scale-in",
            ).length,
      );

  // A panel opens with the shared scale-in, the motion gate's standard case
  // for something the reader asked for: on a wide screen the Product
  // dropdown, on a phone the menu itself.
  test("panels open with the scale-in", async ({ page, isMobile }) => {
    await page.goto("/");
    const [button, panel] = isMobile
      ? ["marketing-menu-button", "marketing-menu-panel"]
      : ["marketing-nav-product", "marketing-nav-product-panel"];
    await page.getByTestId(button).click();
    await expect(page.getByTestId(panel)).toBeVisible();
    expect(await scaleIns(page, panel)).toBe(1);
  });
});

test.describe("the home audit", () => {
  const bringIntoView = (page: Page) =>
    page.locator("#audit-stage").evaluate((stage) => {
      window.scrollTo({
        top: stage.getBoundingClientRect().top + window.scrollY - 72,
        behavior: "instant",
      });
    });
  const entities = (page: Page) => page.locator(".audit-count-value");
  const callGroup = (page: Page) => page.getByRole("group", { name: /^Your call on / });

  /** Scroll to `progress` (0–1) of the audit's pinned stretch. */
  const scrubTo = (page: Page, progress: number) =>
    page.locator(".story-audit-track").evaluate((track, p) => {
      const pin = track.querySelector<HTMLElement>(".story-audit-pin");
      if (!pin) throw new Error("no pinned film");
      const box = track.getBoundingClientRect();
      const rest = Number.parseFloat(getComputedStyle(pin).top);
      window.scrollTo({
        top: window.scrollY + box.top - rest + (box.height - pin.offsetHeight) * p,
        behavior: "instant",
      });
    }, progress);

  /**
   * Wait until neither the page nor the film moves. Counted in frames as well
   * as time: on a slow machine one frame can outlast any short wait, and says
   * nothing about whether the page has stopped.
   */
  const atRest = (page: Page) =>
    page.evaluate(
      () =>
        new Promise<void>((resolve) => {
          const place = () =>
            `${String(window.scrollY)}/${String(document.querySelector(".audit-rail")?.getBoundingClientRect().top)}`;
          let last = place();
          let since = performance.now();
          let frames = 0;
          const look = (now: number) => {
            const at = place();
            if (at === last) frames += 1;
            else [last, since, frames] = [at, now, 0];
            if (frames >= 12 && now - since >= 200) resolve();
            else requestAnimationFrame(look);
          };
          requestAnimationFrame(look);
        }),
    );

  /** Press a step on the rail and wait for the film to arrive and rest. */
  const jumpToStep = async (page: Page, name: string) => {
    const audit = page.getByTestId("marketing-audit");
    await audit.getByRole("button", { name }).click();
    await expect(audit).toHaveAttribute("data-step", String(Number(name.charAt(5)) - 1));
    await atRest(page);
  };

  /**
   * Press a button in the film where it is, as a visitor does. Playwright's
   * own click scrolls the page when it retries, and here scrolling is the
   * playhead: it moves the film to another step and hides the button.
   */
  const press = async (page: Page, button: Locator) => {
    const spot = () =>
      button.evaluate((node) => {
        const box = node.getBoundingClientRect();
        const middle = { x: box.left + box.width / 2, y: box.top + box.height / 2 };
        return node.contains(document.elementFromPoint(middle.x, middle.y)) ? middle : null;
      });
    await expect(async () => {
      await atRest(page);
      expect(await spot(), "the button is on screen with nothing over it").not.toBeNull();
    }).toPass({ timeout: 10_000 });
    const at = await spot();
    if (!at) throw new Error("the button moved away before it was pressed");
    await page.mouse.click(at.x, at.y);
  };

  /** Scroll to a scene, again if the page was still laying itself out the first time. */
  const scrubToScene = (page: Page, progress: number, scene: string) =>
    expect(async () => {
      await scrubTo(page, progress);
      await atRest(page);
      await expect(page.getByTestId("marketing-audit")).toHaveAttribute("data-scene", scene, {
        timeout: 500,
      });
    }).toPass({ timeout: 15_000 });

  // Scrolling alone shows all four steps, in both directions, with nothing to
  // click; the film stays pinned while it does.
  test("scrolling plays all four steps, forwards and back", async ({ page }) => {
    await page.goto("/");
    const audit = page.getByTestId("marketing-audit");
    // Far from the reader it is the poster, still: the whole story in one frame.
    await expect(audit).toHaveAttribute("data-scene", "holds");
    await expect(audit).toHaveAttribute("data-still", "true");

    const railTop = async () => (await page.locator(".audit-rail").boundingBox())?.y ?? NaN;
    let pinnedAt = NaN;
    for (const [progress, scene] of [
      [0.02, "zone"],
      [0.2, "call"],
      [0.45, "called"],
      [0.6, "audit"],
      [0.8, "unmerged"],
      [0.95, "holds"],
    ] as const) {
      await scrubTo(page, progress);
      await expect(audit).toHaveAttribute("data-scene", scene);
      if (scene === "zone") pinnedAt = await railTop();
    }
    // Polled: on a short phone the film rides up for the two long steps, and
    // slides back over a transition when the last one shows.
    await expect.poll(async () => Math.abs((await railTop()) - pinnedAt)).toBeLessThan(2);
    await expect(audit.getByText("Joined by your always-match rule")).toBeVisible();

    await scrubTo(page, 0.6);
    await expect(audit).toHaveAttribute("data-step", "2");
    await scrubTo(page, 0.02);
    await expect(audit).toHaveAttribute("data-scene", "zone");
    await expect(audit).toHaveAttribute("data-running", "false");
  });

  // A visitor who makes the calls keeps them: scrolling on carries their
  // choices to the next run, and never decides a pair for them.
  test("a visitor's own calls are carried on by the scroll", async ({ page }) => {
    await page.goto("/");
    const audit = page.getByTestId("marketing-audit");
    await scrubToScene(page, 0.2, "call");
    await expect(callGroup(page)).toHaveAccessibleName("Your call on Meridian Supply");
    await expect(entities(page)).toHaveText("6");
    await press(page, audit.getByRole("button", { name: "Keep separate" }));
    await expect(callGroup(page)).toHaveAccessibleName("Your call on Wrenfield");
    await scrubTo(page, 0.45);
    await framesSettled(page);
    await expect(callGroup(page)).toHaveAccessibleName("Your call on Wrenfield");
    await scrubTo(page, 0.95);
    await expect(audit).toHaveAttribute("data-scene", "holds");
    await expect(audit.getByText(/Kept apart by your never-match rule, as E-2077/)).toBeVisible();
    // Back at the first step it starts clean, on the usual path again.
    await scrubTo(page, 0.02);
    await expect(audit).toHaveAttribute("data-scene", "zone");
    await scrubTo(page, 0.95);
    await expect(audit.getByText("Joined by your always-match rule")).toBeVisible();
  });

  test("keeping Meridian's pair apart carries through, and the rail can jump", async ({ page }) => {
    await page.goto("/");
    const audit = page.getByTestId("marketing-audit");
    await bringIntoView(page);
    await jumpToStep(page, "Step 2: Your calls");
    await press(page, audit.getByRole("button", { name: "Keep separate" }));
    await expect(entities(page)).toHaveText("6");
    await expect(audit.getByRole("status")).toContainText("Your call on Wrenfield");
    // On a short phone the rail is under the header during the two long steps,
    // so a visitor there scrolls on instead of pressing it.
    const railCovered = await page.evaluate(() => {
      const header = document.querySelector('[data-testid="marketing-header"]');
      const rail = document.querySelector(".audit-rail");
      if (!header || !rail) throw new Error("no header or rail");
      return rail.getBoundingClientRect().top < header.getBoundingClientRect().bottom;
    });
    if (railCovered) await scrubTo(page, 0.95);
    else await jumpToStep(page, "Step 4: It holds");
    await expect(audit).toHaveAttribute("data-scene", "holds");
    await expect(audit.getByText(/Kept apart by your never-match rule, as E-2077/)).toBeVisible();
  });

  // Every decision from the keyboard alone: letting AI decide within the
  // policy, deciding the pair it left, and undoing one of its decisions.
  // Focus follows the work, so nothing strands the keyboard.
  test("AI decides within the policy, the person decides the rest, all from the keyboard", async ({
    page,
  }) => {
    await page.goto("/");
    const audit = page.getByTestId("marketing-audit");
    await bringIntoView(page);
    await audit.getByRole("button", { name: "Step 2: Your calls" }).focus();
    await page.keyboard.press("Enter");
    await expect(audit).toHaveAttribute("data-scene", "call");

    const ai = audit.getByRole("button", { name: "Let AI decide" });
    await ai.focus();
    await page.keyboard.press("Space");
    await expect(ai).toHaveAttribute("aria-pressed", "true");
    // The policy decides the two pairs it is sure about, and says so.
    await expect(entities(page)).toHaveText("5");
    await expect(audit.getByRole("status")).toContainText(
      "AI decided 2 pairs at 85% sure or more, each marked as its own and undoable.",
    );
    await expect(callGroup(page)).toHaveAccessibleName("Your call on Fennick & Rowe");

    const merge = audit.getByRole("button", { name: "Merge", exact: true });
    const keep = audit.getByRole("button", { name: "Keep separate" });
    await page.keyboard.press(nextControlKey(page));
    await expect(merge).toBeFocused();
    await page.keyboard.press(nextControlKey(page));
    await expect(keep).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(audit).toHaveAttribute("data-scene", "called");

    const undo = audit.getByRole("button", { name: "Undo the AI's decision on Meridian Supply" });
    await undo.focus();
    await page.keyboard.press("Enter");
    await expect(audit).toHaveAttribute("data-scene", "call");
    await expect(entities(page)).toHaveText("6");
    await expect(merge).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(audit).toHaveAttribute("data-scene", "called");
    await expect(entities(page)).toHaveText("5");
    const history = audit.getByRole("complementary", { name: "History" });
    await expect(history).toContainText("merged Meridian Supply, after undoing the AI's decision");
    await expect(history).toContainText("kept Fennick & Rowe separate, which AI left to you");
  });

  test("the window never changes height as the film cuts or the queue is decided", async ({
    page,
  }) => {
    await page.goto("/");
    const audit = page.getByTestId("marketing-audit");
    await bringIntoView(page);
    const height = () =>
      page.locator(".audit-window").evaluate((node) => node.getBoundingClientRect().height);
    const heights: number[] = [];
    for (const step of [1, 2, 3, 4]) {
      const name = [
        "Step 1: The gray zone",
        "Step 2: Your calls",
        "Step 3: Unmerge",
        "Step 4: It holds",
      ][step - 1];
      await jumpToStep(page, name ?? "");
      heights.push(await height());
    }
    // And through every state of the queue: AI deciding, cleared, undone, off again.
    await jumpToStep(page, "Step 2: Your calls");
    heights.push(await height());
    await press(page, audit.getByRole("button", { name: "Let AI decide" }));
    heights.push(await height());
    await press(page, audit.getByRole("button", { name: "Keep separate" }));
    await expect(audit).toHaveAttribute("data-scene", "called");
    heights.push(await height());
    await press(page, audit.getByRole("button", { name: "Undo the AI's decision on Wrenfield" }));
    heights.push(await height());
    await press(page, audit.getByRole("button", { name: "You decide" }));
    heights.push(await height());
    expect(Math.max(...heights) - Math.min(...heights)).toBeLessThan(1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
  });
});

// #1525: the three content pages that had no Meridian moment. /security's
// isolation figure and the resolution figure on /faq and /contact sit under
// each intro, in the first screen, so each plays itself once when seen.
test.describe("/security, /faq and /contact scenes", () => {
  const answer = (page: Page) =>
    page
      .getByTestId("isolation-figure")
      .locator(".isolate-answer")
      .evaluate((node) => Number(getComputedStyle(node).opacity));

  test("the record stays on its side, the other side hears not found, and Replay runs it again", async ({
    page,
  }) => {
    await page.goto("/security");
    const figure = page.getByTestId("isolation-figure");
    await figure.scrollIntoViewIfNeeded();
    await expect.poll(() => answer(page)).toBeGreaterThan(0.95);
    await expect(figure.locator(".isolate-golden")).toContainText("Meridian Supply");
    await expect(figure.locator(".isolate-answer")).toHaveText("Not found");
    await page.getByTestId("security-isolation-stage-replay").click();
    await expect.poll(() => answer(page)).toBeLessThan(0.05);
    await expect.poll(() => answer(page)).toBeGreaterThan(0.95);
  });

  test("/faq and /contact resolve the same Meridian Supply the home story follows", async ({
    page,
  }) => {
    for (const path of ["/faq", "/contact"]) {
      await page.goto(path);
      const figure = page.getByTestId("resolution-figure");
      await expect(figure.locator(".resolve-golden"), path).toContainText("Meridian Supply");
      await expect(figure.locator(".resolve-record"), path).toHaveCount(3);
    }
  });

  test("with reduced motion each is its finished picture", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    for (const [path, testId] of [
      ["/security", "isolation-figure"],
      ["/faq", "resolution-figure"],
      ["/contact", "resolution-figure"],
    ] as const) {
      await page.goto(path);
      const figure = page.getByTestId(testId);
      await expect(figure).toBeVisible();
      expect(
        await figure.evaluate((node) => node.getAnimations({ subtree: true }).length),
        path,
      ).toBe(0);
    }
  });

  test("isolation figure poster visual baseline @visual", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/security");
    await page.addStyleTag({
      content: '[data-testid="marketing-header"] { visibility: hidden !important; }',
    });
    await expect(page.getByTestId("isolation-figure")).toHaveScreenshot(
      "marketing-isolation-figure.png",
    );
  });
});
