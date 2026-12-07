# Rehearsal: the front door (#1403)

Gold: no stageshow example was copied. The login scene starts from this
repo's own home hero (`components/marketing/scene/hero-scene.tsx`), which
already tells Meridian Supply's story in the shared marks; it keeps the
hero's recipe (records drift in, line up, stack behind the one inverted
golden record; CSS on a server component, `ScenePlayback` for Replay, the
normal styles as the poster) and changes the stage (a column beside the
card, or a 304px band on a phone), the copy and the timing. Two stageshow
golds lent an interaction without being filmed side by side: `loading`
(slots drawn at the content's own geometry, resolving in order) for
/welcome's provisioning ground, and `reorder` (the others making room) for
/join's shuffle.

Beats:

- `/login`: three spellings of Meridian Supply drift in scattered, hold,
  line up, stack; the golden record fades in below the stack and rises into
  place; it holds. Plays once (4.2s), with Replay.
- `/welcome`: identity → name (live slug on the ground) → what it resolves
  (the record mark takes its slot) → provisioning (each piece lands when the
  status endpoint reports its phase) → ready. Moves only on input or a
  reported phase.
- `/join`: the invite and the role's line; on a confirmed join the records
  shuffle one cell along and the newcomer steps into the first.

Captured: `/login`'s scene at 1280 and 390 (`film.mjs --gate`), light, with
reduced-motion stills at both widths; every /welcome beat and /join as
section baselines in light and dark on three device projects.

Gate, both widths, last line:

> rehearsal passed (necessary, not sufficient: references/verify.md and the
> fresh eye in review.md still stand)

How it was filmed: `/login` (Google sign-in on) served by `next start` on a
private port with the functional tier's mock environment, filmed through a
scratch adapter — the scene is not a kit `Stage`, so the adapter marks
`#login-scene-stage` as `.ss-stage` after hydration and presses the scene's
own Replay so the film starts at the play's first frame. The adapter and
the skill's `node_modules` were never committed.

Film:

- 390 — "div.scene-record runs only 1px past the top edge" (13 frames from
  2.1s) → the band's stack was 1px out → tighter band records, an 18px step
  and a 26px golden offset; clears both edges.
- 390 sheet, 0.0–0.3s → scattered records covered each other's names in the
  short band → band records 51px tall and spread symmetrically; three stand
  apart while they hold.
- 390 and 1280 sheets, the golden record's arrival → it faded in place,
  half-transparent over the API record's title (two titles in one frame) →
  it now fades in below the settled stack, where nothing lies under it, and
  rises into place opaque.
- 1280 sheet, the held scatter → the Salesforce and CSV cards ran past the
  stage into the column's clip → the sideways reach is 0.6 of the path.
- 1280 — "touching: strong.scene-record-title … is overlapping
  dl.scene-record-fields" (6 frames from 0.0s) → stands: the cards are
  rotated in the scatter, and the check compares axis-aligned boxes of
  rotated text; the note stops the moment they straighten, and no frame
  shows text over text.

Not filmed with `film.mjs`, and why: /welcome's provisioning scene and
/join's shuffle exist only behind the Google callback's sealed pending
identity, and `film.mjs` opens a cookie-less page and cannot press. They
were rehearsed through the functional tier instead: `front-door.spec.ts`
holds a slow phase over several polls (the scene waits), delivers two phases
at once (both land together, nothing queued), and the section baselines are
each beat's poster, reviewed image by image in both themes.

Review: no fresh-eye review (`references/review.md`) by a second reviewer.

Assumptions: the provisioning phases' order and words are #1720's
(`signup-status.ts`); the founder tour offer (#1404) will hang from the
ready beat, which therefore holds instead of redirecting.

Unresolved: none known.

Not checked: the golds filmed side by side; a second reviewer; the
/welcome and /join scenes through `film.mjs` (above); the WebKit frame rate
on CI hardware (see PR #1774's Measurements for the container figures).
