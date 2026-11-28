import type { Page } from "@playwright/test";

/**
 * What moved on a page, for the specs that hold motion to its rules.
 *
 * Shared by the marketing scene specs (did the card's morph run?) and the app's
 * motion guard (did a keyboard path start anything at all?). The two questions
 * are opposite, and they need the same instrument.
 *
 * Every CSS and Web Animations animation is recorded by NAME, never by
 * reaching into its target: a view-transition pseudo-element can be torn down
 * under any other kind of access, and a finished one throws on most of them.
 */

interface MotionWindow {
  __motionSeen?: Set<string>;
  __viewTransitions?: number;
}

/**
 * Start recording every animation that STARTS from this moment on.
 *
 * Two instruments, because each misses something the other catches:
 *
 *   - a per-frame sample of `document.getAnimations()`, which sees
 *     view-transition pseudo-elements and script-created animations;
 *   - an `animationstart` listener, which sees a CSS animation even if it is
 *     shorter than a frame and finishes between two samples.
 *
 * Animations that were already running when the recording started (a
 * skeleton's sheen, the `Working` dots, a spinner) are excluded by their start
 * time, so an indicator that was on screen before the action is not mistaken
 * for motion the action caused. CSS transitions are not recorded: a colour
 * change acknowledging a hover or focus is part of the motion scale's
 * `--duration-instant`, not an animation in the frequency gate's sense.
 *
 * Blind spot, by construction: `motion/react` animating inline styles on
 * `requestAnimationFrame` creates no animation object at all. The app keeps
 * that tool to gestures (`review/swipe-card.tsx`), which no keyboard path
 * reaches.
 */
export async function recordAnimations(page: Page): Promise<void> {
  await page.evaluate(() => {
    const seen = new Set<string>();
    (window as MotionWindow).__motionSeen = seen;
    const mark = Number(document.timeline.currentTime ?? 0);
    const name = (animation: Animation) =>
      animation instanceof CSSAnimation
        ? animation.animationName
        : `script:${animation.id || "anonymous"}`;
    document.addEventListener(
      "animationstart",
      (event) => {
        seen.add(event.animationName);
      },
      true,
    );
    const tick = () => {
      for (const animation of document.getAnimations()) {
        if (animation instanceof CSSTransition) continue;
        if (animation.startTime !== null && Number(animation.startTime) < mark) continue;
        seen.add(name(animation));
      }
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
}

/** Every animation name recorded since {@link recordAnimations}. */
export async function seenAnimations(page: Page): Promise<string[]> {
  return page.evaluate(() => [...((window as MotionWindow).__motionSeen ?? [])]);
}

/**
 * Count every `document.startViewTransition` call the page makes.
 *
 * Installed as an init script, so call it BEFORE the navigation it should
 * cover: it wraps the method before any of the page's own code runs, which is
 * the only way to see a transition React starts during the first render. A
 * browser without the API keeps a count of zero, which is also the truth.
 */
export async function countViewTransitions(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const motion = window as MotionWindow;
    motion.__viewTransitions = 0;
    if (!("startViewTransition" in document)) return;
    const start = document.startViewTransition.bind(document);
    document.startViewTransition = ((...args: Parameters<Document["startViewTransition"]>) => {
      motion.__viewTransitions = (motion.__viewTransitions ?? 0) + 1;
      return start(...args);
    }) as Document["startViewTransition"];
  });
}

/** How many view transitions the page has started since it loaded. */
export async function viewTransitions(page: Page): Promise<number> {
  return page.evaluate(() => (window as MotionWindow).__viewTransitions ?? 0);
}

/**
 * Wait until every finite animation on the page has finished.
 *
 * Infinite indicators (a skeleton's sheen, the `Working` dots, a spinner) never
 * finish, so they are allowed to keep running; everything else, such as an
 * entrance that played when a query landed, must be done. Call it before
 * {@link recordAnimations} when the question is "did THIS action move
 * anything", so motion the page was already making is not charged to it.
 */
export async function animationsSettled(page: Page): Promise<void> {
  await page.waitForFunction(() =>
    document.getAnimations().every((animation) => {
      const iterations = animation.effect?.getTiming().iterations ?? 1;
      return iterations === Infinity || animation.playState !== "running";
    }),
  );
}
