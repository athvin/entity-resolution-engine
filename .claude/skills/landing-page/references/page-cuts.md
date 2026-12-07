# Page cuts and the card-to-page morph

How the marketing pages hand over to each other, and what each part of it was
found to need. Reached from [`../SKILL.md`](../SKILL.md).

Pages cut into each other through React 19.3's `<ViewTransition>` (`cut.tsx`):
page-kit's `Page` wraps every content page, and a page that does not use `Page`
wraps itself in a two-line default export rather than re-indenting a large file
other sessions edit. The layout cannot host it: a layout persists across navigations
and never enters or exits. The global clamp matches `*`, which does not reach
`::view-transition-*`, so `cut.css` zeroes those under reduced motion itself.

**The old page is hidden on commit, never faded** (#1621). A 150 ms fade-out
plus a 150 ms hold before the new page's rise left the page a reader had left
on screen for about half a second. `animation: none` alone is not enough: it
also removes the UA's fade, so the old picture would stay fully opaque until
the transition ends; it takes `opacity: 0`. The header nav fetches a dropdown's
pages on pointer or focus intent (a `<Link>` in a `hidden` panel is never in
the viewport, so Next's own prefetch started only on open), and every nav link
shuts the menus in `onNavigate` rather than on the next `pathname`.
`marketing-scenes.spec.ts` holds all three.

**The card a reader clicks opens into the page it leads to.** `PageMorph` in
`cut.tsx` is a shared-element `<ViewTransition>` with one name per destination
(`morphName(path)`). Today it runs from `/product`'s "What DupeZero does" grid
(`CardGrid morph`) and from home's egress golden record into the heading of
each feature page (`PageIntro morph="<path>"`).

- **Unpaired, it is the page's own cut.** Any other way in or out plays the
  `marketing-cut` enter and exit, so naming an element changes nothing there.
- **It is opt-in.** A page that carries one name twice drops the whole
  transition, cut and all. `marketing-cut.test.ts` holds the grid to distinct
  names, and each card to a destination heading with its name.
- **The motion is a container transform.** It runs on an opaque surface, so
  neither page shows through, and each picture is pinned at its own size so
  text is never magnified. It was filmed at a tenth of its speed with the
  Chromium DevTools protocol's `Animation.setPlaybackRate`.
- **Test by animation name, never by pseudo-element.** `page-morph-surface`
  runs only when React paired the two elements.
