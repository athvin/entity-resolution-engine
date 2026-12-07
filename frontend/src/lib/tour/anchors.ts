/**
 * Finding the element a step points at (#1405).
 *
 * A step names an anchor id and the element carries `data-tour="<id>"`. That
 * attribute is the only thing the engine ever looks for: never a class, never
 * a text, because both change for reasons that have nothing to do with the
 * tour (a restyle, a row's names landing) and a tour that silently loses its
 * target is the failure this rule exists to prevent.
 */

/** How long a step waits for its anchor before saying it is not on screen. */
export const ANCHOR_TIMEOUT_MS = 3000;

/** How often the wait re-checks, for changes no mutation reports: a media
 * query swapping the nav rail for the bottom tabs, say. */
const POLL_MS = 100;

const ANCHOR_ID = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;

/** The selector for one anchor id. Ids are kebab-case constants written in
 * this repo; anything else is a bug, so it throws rather than being escaped. */
export function anchorSelector(id: string): string {
  if (!ANCHOR_ID.test(id)) throw new Error(`not a tour anchor id: ${JSON.stringify(id)}`);
  return `[data-tour="${id}"]`;
}

/** Whether an element is rendered at all: `display: none`, or inside
 * something that is, has no boxes. */
export function isRendered(element: Element): boolean {
  return element.getClientRects().length > 0;
}

/**
 * The first rendered element carrying this anchor id.
 *
 * "Rendered" is what lets one id sit on two elements: the desktop nav rail and
 * the phone's bottom tabs both carry `nav-records`, and only one of them is
 * displayed at a time.
 */
export function findAnchor(id: string, root: ParentNode = document): HTMLElement | null {
  for (const element of root.querySelectorAll<HTMLElement>(anchorSelector(id))) {
    if (isRendered(element)) return element;
  }
  return null;
}

/** The anchor id of the element an event happened in, if any. */
export function anchorOf(target: EventTarget | null): string | null {
  if (!(target instanceof Element)) return null;
  return target.closest("[data-tour]")?.getAttribute("data-tour") ?? null;
}

/**
 * Wait for an anchor to be rendered, for at most `timeoutMs`. Resolves with
 * the element, or with `null` when it never came or the wait was aborted, so
 * the caller can show the "not on screen" fallback and the tour never hangs.
 */
export function waitForAnchor(
  id: string,
  options: { timeoutMs?: number; signal?: AbortSignal; root?: ParentNode } = {},
): Promise<HTMLElement | null> {
  const { timeoutMs = ANCHOR_TIMEOUT_MS, signal, root = document } = options;
  return new Promise((resolve) => {
    const found = findAnchor(id, root);
    if (found || signal?.aborted) {
      resolve(found);
      return;
    }
    let settled = false;
    const finish = (element: HTMLElement | null) => {
      if (settled) return;
      settled = true;
      observer.disconnect();
      clearInterval(poll);
      clearTimeout(timer);
      signal?.removeEventListener("abort", onAbort);
      resolve(element);
    };
    const check = () => {
      const element = findAnchor(id, root);
      if (element) finish(element);
    };
    const onAbort = () => {
      finish(null);
    };
    const observer = new MutationObserver(check);
    observer.observe(root instanceof Document ? root.documentElement : root, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["data-tour", "class", "style", "hidden"],
    });
    const poll = setInterval(check, POLL_MS);
    const timer = setTimeout(() => {
      finish(null);
    }, timeoutMs);
    signal?.addEventListener("abort", onAbort);
  });
}
