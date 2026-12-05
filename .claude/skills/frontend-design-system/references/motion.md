# Motion: when to animate, and the two things that behave differently here

## Contents

- The gate: should this animate at all
- Seen while watching: the rule for state-change motion
- Trap 1: `prefers-reduced-motion` does not reach `motion/react`
- Trap 2: Playwright's `animations: "disabled"` does not either
- Trap 3: fading muted text fails the axe gate
- Which tool, in order of preference
- The property and curve rules
- The one existing worked example

Motion on this product has a narrow job, set by `references/frontend-design.md` §3.3:
it **explains a state change** — "a merged pair visually collapsing into one
entity" — rather than decorating. A fade-and-slide-up on every section and a
hover transition on every card are the generic default and read as generated.

## The gate: should this animate at all

Frequency decides, before anything else. This gate is meant to produce zero
lines of code sometimes, and that is a success rather than a dodge.

| How often a user triggers it | Decision |
|---|---|
| Hundreds of times a day — keyboard shortcuts, the ⌘K palette | **No animation.** Stop here. |
| Tens of times a day — row hover, list navigation | Near-imperceptible or nothing |
| Occasional — dialogs, drawers, toasts, a merge confirmation | Standard animation |
| Rare — onboarding, a first successful run | The one place a flourish is affordable |

**A keyboard-initiated action is a disqualifier, not a judgement call.** The
command palette is the spine of this app; it must feel instant.

## Seen while watching: the rule for state-change motion

The gate decides how much motion a moment may have. This rule decides **when**
it may play, and it holds for every surface that shows server state:

> **The first render of every surface is a still picture of its current
> state. Motion plays only when a value changes while the user is watching,
> because a later read or poll shows it. Nothing moves when data first
> arrives, and nothing moves at click time for a lake change.**

Two reasons, either of which would be enough:

- **Honesty.** A lake mutation is a job (§4 of the design doc). Motion tied to
  the click would show an entity merged or split before the lake says so; motion
  tied to a later read can only show what the server has already reported. A
  steward's unmerge therefore removes nothing when pressed: the rows wait,
  labelled with the job that will split them, and leave when a read shows they
  have.
- **Stable gates.** A screenshot baseline and the axe sweep only ever load a
  page and look at it. If a freshly loaded page never animates, neither can
  sample a frame mid-motion: Trap 2 and Trap 3 below cannot fire there.

It also rules out three things that look like polish and are not:

- **Count-ups.** A figure that runs from 0 to 812 shows 811 values that never
  existed. A figure that changed shows its old value and then its new one.
- **Progress filled in between polls**, and time estimates. Both draw a state
  the server never reported.
- **An entrance when data first arrives**, on any surface built from now on.
  (Older surfaces had one, each reviewed when its surface is next changed. The
  dashboard tiles' fade and the source wizard's first step were removed in
  #1524: a tile's figure now rises in only when it is seen to change, and a
  wizard step enters only when the reader moves to it.)

### In code: `src/lib/use-motion.ts`

`useObservedChange(value)` counts the changes to `value` seen while the page was
visible, from this component's mount. It is `0` on the first render and after a
remount, and a change that lands in a hidden tab is absorbed without counting.
`undefined` means "not known yet", so a query's data arriving is not a change:
observe `query.data?.state` from the first render, and use `null` when "none" is
itself a value to watch (the dashboard's "no job in flight").
Use the count as the moving element's `key`, and add the class only when it is
non-zero, so the first render carries none:

```tsx
const seen = useObservedChange(task.state);
<span key={seen} className={seen > 0 ? "animate-mark-in" : undefined} />
```

The new key remounts the element, which restarts its CSS animation, and the CSS
reduced-motion clamp applies as it does to any `animate-*` class. Pass an
`equals` for anything structural, or every refetched object counts as a change.

Two more hooks follow the same rules, `undefined` included, for lists:

- **`useLeaving(rows, keyOf)`** is the removal queue an exit needs. A row a
  fresh read no longer holds stays in its old place, marked `leaving`, long
  enough for `animate-row-leave`, then goes. That keyframe folds the row with
  a transform and never touches opacity, so muted text in it keeps its
  contrast at every frame.
- **`useArrivals(keys)`** marks the keys that arrived while watched, for an
  entrance class.

`useMotionAllowed()` is for the motion that clamp cannot reach: a Web Animations
call, a `motion/react` animation, a `document.startViewTransition` started by
hand. It is false under reduced motion, in a hidden tab, and on the server.

### The worked example: the run rail

`src/components/runs/pipeline-rail.tsx` is the rule applied to a surface
that changes on its own: a run's task ledger, polled while the job can move.

- **Each station observes its own state** (`useObservedChange(task.state)`)
  and plays `mark-in` on the glyph inside a mark whose box never changes.
- **The connector after a station** fills (`rail-fill`, across; `rail-fill-y`,
  down) when that station is seen to finish.
- **The one-line summary** moves with `rise-in` and keeps its height by
  truncating.
- **A failure does not move.** It is said with weight, a heavy mark, a label
  and the reason.
- **Opening a run mid-way shows the rail at rest.** The finish card plays only
  for a reader who saw the run finish (`data-watched`), observed as
  `state === "succeeded"`. Because `undefined` while loading is "not known
  yet", opening a finished run is not seeing it finish.
- **Each finished station says what it reported** (#1520), on a result line
  whose box is reserved from the first render (a non-breaking space while it
  waits), so a landing result never resizes the station. The words come only
  from the BFF's allowlisted `facts` (`lib/domain/task-facts.ts`) and are put
  into sentences by `lib/domain/run-steps.ts`; they `rise-in` only when a poll
  is seen to bring them.
- **A station opens its panel** — what the step does on every run, and what
  it did on this one. That is a disclosure, often opened from the keyboard,
  so it does **not** animate.

### Replay: motion the reader asks for

A finished run opens still, so a reader who was not watching never sees it
move. **Replay** (`runs/run-steps.tsx`, `lib/domain/run-replay.ts`) is the
sanctioned way: a button that plays the recorded ledger back at a compressed
clock, and it is the pattern for any "show me what happened" on a settled
surface.

- **It replays, never invents.** Steps run in the order the ledger recorded
  them starting, and each lands on exactly its recorded row — state,
  duration, result. Only the clock is compressed, and the card says so ("the
  recorded 3m 05s, in 6s").
- **It drives the live rail's own motion.** The replayed ledger is handed to
  the same `PipelineRail`, so every `mark-in`, `rail-fill` and `rise-in` is
  the change-while-watching rule firing on states the replay feeds it. There
  is no second animation system to keep honest.
- **It re-renders only at step boundaries**, never per frame.
- **It is offered only where motion is allowed** (`useMotionAllowed`): under
  reduced motion, the finished rail already is the replay's last frame, and a
  replay in a tab that goes hidden stops rather than finishing unwatched.

To see it move in the mock tier, start a run in a **watch org**
(`watchOrg(project)` in `tests/functional/helpers.ts`). There the mock
advances a job one task per poll of its ledger (`WATCH_ORGS` in
`tests/mock-erserver/server.mjs`); everywhere else a submitted job stays
queued, which other journeys rely on. `tests/functional/run-rail.spec.ts` is
the journey: watched, revisited, under reduced motion, a reader parked at the
page's foot, and the run that explains itself — results at rest, a step's
panel, Replay, and the narrowed ledger a viewer's browser receives.

### The first hour: a hand-off that opens into the run

Two first-run surfaces end in a job, and both now hand the reader to it the
way a "watch" link does (#1524):

- **The source wizard's activation** marks each of its three requests as it is
  seen to land (`mark-in`; the house's working dots while one is in flight),
  then holds the sample run's row in the query cache, marks the run as
  opening (`openRun`) and navigates, its card renamed after the run
  (`RunMorph`). Holding the
  row first is the point: the run page then renders its header in the
  navigation's first commit, which is what lets the pair morph. Without it the
  page opened on a skeleton and nothing could pair.
- **A morph's source must be on screen.** React leaves a view-transition pair
  out when its element is outside the viewport, and when every other name
  resolves to `none` it starts no transition at all. On a phone the review
  step is read scrolled down to its button, so the activation card that
  replaced it rendered above the viewport and the morph silently never ran
  (desktop's shorter page hid this). The card now scrolls into view, instantly,
  when activation starts. Any source that appears in place of something the
  reader scrolled through needs the same.
- **A pushed morph is best-effort; do not gate a journey on it.** Even with the
  row held, the run page's code prefetched at activation start and the card in
  view, the wizard's morph paired in about three runs of four under three
  parallel Playwright projects. A cause that fits was pinned down in #1645
  (the run-open type claimed by an unrelated commit while the push suspends,
  below), and the wizard now marks the run instead; its own rate has not been
  re-measured, so the annotation stays. So `grow.spec.ts` gates on landing and on the
  card being in view, and records the morph as an annotation. When you do
  assert a morph, count view transitions (`countViewTransitions`) rather than
  sampling animation names: CI's Linux WebKit stalls frames and the recorder
  once saw nothing but the working dots (#1550).
- **The config studio's publish card** follows each job the publish queued on
  its compact rail (`JobFollow`), with "watch →" opening it into its page.
- **The dashboard's onboarding checklist** marks a step that is seen to
  complete, as a rail station does; a dashboard opened afterwards shows it at
  rest.

### The receipt: a lake change, followed to where it lands

An unmerge (`records/unmerge-receipt.tsx`) is the pattern for any steward
action that is really a job.

- **Pressing removes nothing.** The ticked rows say "split requested", and the
  line under the list (the same line that previewed what the press would do,
  kept below the list so ticking never moves a row) follows the
  `apply_corrections` job on the compact rail.
- **When the job is seen to finish, the entity is read again.** The receipt
  reports what that read shows (`departures`), not what was planned, because
  re-clustering decides where records go. The departed rows fold away and the
  history's new line rises in.
- **A merge does the same with `arrivals`.** "Merge with…" and the manual
  merge follow their apply jobs (`records/merge-receipt.tsx`,
  `manual-merge-receipt.tsx`). The records that arrive rise into the list,
  and the source-record count changes from its old value to its new one.
  The shared parts (follow the job, re-read the entity, the rising sentence)
  are in `records/job-receipt.tsx`.
- **The departing row's own `animationend` removes it**, with a 2s fallback.
  A timer alone lost the exit on CI's Linux WebKit, which held the frame for
  ~940ms after the exit class landed. Test the class being applied (a
  MutationObserver), not the animation clock.
- **To test it,** unmerge in a watch org: the mock's split waits for its
  apply job, as on the server. Elsewhere it lands at once.

### The review inbox

The steward's keyboard loop (j/k/m/n/x) never animates: the guard holds it.
So everything here is either still or seen while watching.

- **Still:** the band scale under each pair (`review/band-scale.tsx`): the
  dataset's two thresholds, the pair's marker and the sentence. It changes
  on every j and k, so it may not move.
- **The staged queue:** a review decision is a staged action that only an
  `apply_corrections` job applies, and nothing starts one on its own. The
  banner offers "Apply them now", follows that job on the compact rail, and
  says "N queued decisions applied" when the count is seen reaching zero.
- **Inbox zero:** the empty state's mark plays only when the queue is seen
  emptying; a queue that loads empty is at rest.

### The threshold editor

The config studio's sliders are direct manipulation, so nothing on the card
animates (`config/threshold-editor.tsx`). The consequence is shown instead:

- the published thresholds stay on the histogram as dashed lines under the
  draft's solid ones;
- each band counts its pairs and says "≈N more / fewer than published";
- every figure is recomputed in the render that moves the thumb.

The same numbers are restated in the publish confirmation, taken at the moment
of publishing, because after that the published thresholds are the draft.

### The first results

This is the app's one flourish (`dashboard/first-results.tsx`), because it
happens once per dataset.

- **The card.** When the first full run is seen to succeed, the onboarding
  checklist gives way to a results card, in the checklist's place:
  - records in, duplicate groups, records folded, golden records out and close
    calls waiting;
  - one decorative bar per figure, which grow from the axis one after another.
- **What does not move.** The figures are at full value from the first frame.
  Arriving after the run finished shows the same card, still
  (`data-watched="false"`).
- **What comes first is a fix.** A resolving job seen to succeed makes the
  dashboard read its metrics, runs and data quality at once, instead of on the
  30 s poll that used to leave "Run full resolution" offered after the run had
  finished.
- **No gap between the two.** The ledger can land after the metrics. A run just
  seen to succeed therefore counts as the first while the ledger catches up
  (`isFirstResults`), so the checklist and the card never leave a gap between
  them.

### Two rare receipts and one reveal (#1352)

- **Provisioning finished.** The admin's new-tenant card and the new-dataset
  wizard (`shell/provision-mark.tsx`) show the house dots while provisioning,
  then a check.
  - When the flip to active is watched, the check marks in, and the sentence
    and the next steps rise in.
  - The flip counts from the create call's own answer, `provisioning`,
    because the first read can already be active.
- **No more `animate-pulse`.** The dataset guard and the dataset list's state
  cell use `Working`. A pulse fades the very word it is meant to show.
- **Evidence that opens on a click.** In the score-band browser and the match
  preview, `WaterfallChart reveal` grows each bar from the axis, each in its own
  direction, 60 ms apart.
  - The bars carry no text, so a scaling bar distorts nothing.
  - The triage loop's charts never reveal: a pair there changes on every key.
- **Reduced motion.** All of these are `motion-safe:`, so a reader who asked
  for less motion gets none, not a 0.01 ms one.

### Dialogs

`components/ui/dialog.tsx` lifts in and drops out: `lift-in` and `fade-in`
on open, then `lift-out` and `fade-out` on close, which are faster and use
the exit easing. Radix holds a closing dialog until its exit ends.

- **Keep a closing dialog mounted.** Close it with `open={false}`; do not
  unmount it on close (`{x && <Dialog …>}`), or the exit never plays. Key it
  per opening if each opening needs fresh state; the review inbox's merge
  dialog does both.
- **An axe check on an open dialog waits for `animationsSettled`,** so it
  reads the dialog a person reads.

The hand-rolled dialogs share the entrance but have no exit. Moving them
onto the primitive is #1378.

### Page transitions

Every Next navigation is a React transition, so a `<ViewTransition>` with any
default class animates **every** navigation into or out of it, ⌘K included.
In the app, one therefore always carries `default="none"`, and animates only
when the specific link asks it to: the run morph below shows how, and why a
`transitionTypes` tag is not reliable for it. The reduced-motion
clamp for the `::view-transition-*` pseudo-elements, which the base-layer clamp
cannot reach, and `::view-transition { pointer-events: none }` live in
`globals.css`, so they hold on app routes as well as marketing ones.

**The worked example: the run morph** (`runs/run-morph.tsx`, #1351, #1645).

- **What morphs.** An active run's dashboard strip, its runs-page card, a
  receipt's rail and the config studio's publish card each open into the run
  page's header, and so does the source wizard's hand-off. Their "watch" links
  carry `runOpenLink(jobId)` (an `onNavigate` that calls `openRun`); the
  wizard calls `openRun` before its `router.push`.
- **Both ends.** Both ends sit in `RunMorph`, which has one name per run and
  `default="none"`. Each reads the run being opened and shares `run-morph`
  only while it is that run's; the header (`page`) clears the mark once it has
  mounted, and a source that unmounts first clears it too.
- **What does not.** The back button, the sidebar, a jobs-table row and ⌘K
  mark nothing. Even with the same name on both pages, the pair resolves to
  `none`, and React then starts no transition at all; the guard counts zero.
- **Why a mark and not a transition type.** It used to be a `run-open`
  transition type, and that lost the morph on a phone: 3 runs in 60 of
  `run-morph.spec.ts` alone, about one in six under parallel projects
  (#1645). React queues transition types on the root, and the first
  transition-lane commit claims them all, whatever it was for. When the run
  page is not cached yet the navigation suspends; if its render is pinged and
  suspends again, the `useDeferredValue` in Next's layout router spawns a
  deferred lane that can commit on its own first. That commit changes
  nothing, and it takes the type with it, so the navigation commits typeless
  and the pair resolves to `none`. On a phone the strip is prefetched only
  once it scrolls into view, so a tap right after scrolling hit it; on a
  desktop the strip is on screen from the start, and its page is cached long
  before the click. Measured with React's DevTools hook and an accessor on the
  root's lanes: every failing run had that lone deferred-lane commit between
  the click and the navigation, and no passing run did. With the mark, the
  same commit still lands in about one run in seven, and the morph survives
  it every time (60 of 60, and 40 of 40 instrumented). **Do not choose a
  view-transition class by type for a navigation that can suspend.**
- **What makes it pair.** The destination must render its end in the
  navigation's first commit, or there is nothing to pair with. `useJob` is
  seeded from the jobs list the link sat on, so the header is there at once
  instead of a skeleton.
- **One name per page.** A duplicate aborts the whole transition, which is why
  the runs table's rows are never wrapped.

### The guard

`tests/functional/motion-guard.spec.ts` presses the inbox's j, k, m, n and x and
drives ⌘K to a page, and fails if any animation starts or any view transition
begins. Its instruments (`tests/functional/motion.ts`, shared with the marketing
scene specs) prove themselves first in the same file: a detector that notices
nothing reads exactly like a clean pass. One blind spot, by construction: a
`motion/react` animation on inline styles creates no animation object, which is
one more reason that tool stays with gestures.

To assert that a motion played, poll the recorder:
`await expect.poll(() => seenAnimations(page)).toContain("mark-in")`. Never use a
one-shot `expect(await seenAnimations(page))` after waiting for the element. An
element is visible from the commit that adds its class, and its animation starts
a frame later, so a read in between finds nothing. CI hit exactly that: a 1.2 s
run read the recorder in that frame (#1381). The one-shot read stays right for
the opposite claim, `toEqual([])` once the page has settled.

## Trap 1: `prefers-reduced-motion` does not reach `motion/react`

`globals.css` has a `@layer base` block that clamps `animation-duration`,
`animation-iteration-count`, `transition-duration` and `scroll-behavior` under
`prefers-reduced-motion: reduce`. That covers **CSS** animations and
transitions, and it covers them globally, so a CSS-driven animation respects the
preference with no work.

`motion/react` animates **inline styles through requestAnimationFrame**. The CSS
clamp does not apply to it, and the only guard in the tree is the one
`review/swipe-card.tsx` carries for its own commit. So any new `motion`
animation must carry its own guard (or use `useMotionAllowed()` from
`src/lib/use-motion.ts`, which also stops it in a hidden tab):

```tsx
const reduced = useReducedMotion();
// then either skip the animation or drop to an opacity-only variant
```

Forgetting it means a user who asked the OS for less motion gets the full
animation, which is an accessibility regression the global CSS rule makes easy
to assume you are safe from.

## Trap 2: Playwright's `animations: "disabled"` does not either

`playwright.config.ts` sets `animations: "disabled"` for screenshots, which
freezes CSS animations and transitions so pixel baselines are stable. It does
**not** freeze rAF-driven inline styles.

So a `motion/react` *entrance* animation on a surface that has a visual baseline
will flake — the screenshot lands at whatever intermediate frame the animation
happened to be on. Either animate it in CSS, or exclude that surface from
baselines. See the frontend-testing skill for how baselines are generated.

## Trap 3: fading muted text fails the axe gate

`--muted-foreground` is `oklch(0.5 0 0)` because that is what clears WCAG AA at
4.5:1 — which means it has **no headroom**. An element part-way through a fade
renders below its own opacity, so muted text mid-fade is under the floor and
`axe` reports `color-contrast` at `serious`.

> **An element containing `text-muted-foreground` must not animate opacity.**
> Use `animate-rise-in`, which moves without fading.

The tempting weaker version of this rule — "just don't *delay* the fade" — is
wrong, and costs a CI cycle to discover. The window is not bounded by first
paint. Anything that mounts when a query resolves begins its fade at an
arbitrary moment, which can be exactly when the sweep samples. Both failures
found while the motion scale was built were this shape:

| What | Why it fired |
|---|---|
| Hero evidence rows | staggered fade — text parked under the floor for the delay |
| Dashboard active-job strip | **no delay at all**; it mounts when the jobs query lands |

Because it depends on when the sample lands, it fails *intermittently*, which
is more expensive than a clean failure.

Opacity entrances remain fine for three things: high-contrast text
(`--foreground` on a card clears 4.5:1 even at a third opacity, which is why
the dashboard's tile figures may fade), decorative `aria-hidden` elements, and
surfaces the sweep cannot reach — a toast or a modal, which exist only after an
interaction the sweep never performs.

Stagger is stricter again: only on elements with no text in them whatsoever.
The marketing hero is the worked example — its five evidence bars stagger
because they sit inside an `aria-hidden` span and animate `transform` alone,
while every word around them is painted at full opacity from the first frame.

This is the same rule as the design language's ban on
`text-muted-foreground/70`, arriving along the time axis instead of through a
class name.

## Which tool, in order of preference

Cheapest thing that works. Do not install a library for a fade.

| Need | Use |
|---|---|
| mount entry, hover, focus, colour/size change | a CSS transition on explicit properties |
| a self-contained loop or sequence that must stay smooth while the main thread is busy | a CSS animation / keyframes |
| drag, gesture, a value derived from pointer position | `motion/react` — `useMotionValue` + `useTransform` |
| exit animation, layout shift, spring physics | `motion/react`, with the reduced-motion guard |

`motion` is already a dependency, so reaching for it costs nothing in the
lockfile — but it does cost the two traps above, which is why CSS comes first.

## The property and curve rules

- **Animate `transform` and `opacity` only.** They are compositor-friendly;
  animating `width`, `height`, `top` or `left` forces layout on every frame.
- **Never `transition: all`** — list the properties. `transition-colors` (as
  `Button` uses) is right; `transition-all` is not.
- **Enter from `scale(0.95)`, not `scale(0)`.** Starting from zero reads as a
  cartoon pop rather than an appearance.
- **Ease out on entrance, ease in on exit.** `ease-in` on something arriving
  feels broken.
- **Gate hover effects** behind `@media (hover: hover) and (pointer: fine)`, or
  they fire as sticky states on touch.
- **Keep it interruptible.** A user action mid-animation must be respected, not
  queued behind it.
- **Extend the existing scale, do not fork it.** Durations and easings come from
  the tokens and utilities already in use; a parallel motion system is a defect.

## The one existing worked example

`src/components/review/swipe-card.tsx` is the only `motion/react` consumer. It
is a **gesture** handler, not an entrance animation, which is why it predates
the guard discussion and why it does not break baselines:

- `useMotionValue(0)` for the drag offset, `useTransform` to derive rotation and
  the two decision-overlay opacities from it;
- `drag="x"` with a threshold, so the gesture itself carries the decision;
- `useAnimate` for the commit, at `duration: 0.18` — fast enough to feel like a
  consequence of the gesture rather than a separate event.

Copy its shape for anything gesture-driven. Do not copy it for an entrance.
