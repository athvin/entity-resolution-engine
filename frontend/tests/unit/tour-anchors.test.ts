import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  anchorOf,
  anchorSelector,
  findAnchor,
  isRendered,
  waitForAnchor,
} from "@/lib/tour/anchors";

/**
 * jsdom lays nothing out, so `getClientRects` is always empty there. The tests
 * decide what is "rendered" instead: an element is, unless it (or an
 * ancestor) carries `hidden`, which is what `display: none` means here.
 */
beforeEach(() => {
  vi.spyOn(Element.prototype, "getClientRects").mockImplementation(function (this: Element) {
    const shown = this.closest("[hidden]") === null;
    return (shown ? [new DOMRect(0, 0, 10, 10)] : []) as unknown as DOMRectList;
  });
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  document.body.innerHTML = "";
});

function mount(html: string) {
  document.body.innerHTML = html;
}

function byId(id: string): HTMLElement {
  const element = document.getElementById(id);
  if (!element) throw new Error(`no #${id}`);
  return element;
}

describe("anchorSelector", () => {
  it("selects by the data-tour attribute", () => {
    expect(anchorSelector("nav-records")).toBe('[data-tour="nav-records"]');
  });

  it("refuses anything that is not a kebab-case id", () => {
    expect(() => anchorSelector('x"]')).toThrow(/not a tour anchor id/);
    expect(() => anchorSelector("Nav Records")).toThrow();
    expect(() => anchorSelector("")).toThrow();
  });
});

describe("findAnchor", () => {
  it("finds the element carrying the id", () => {
    mount('<button data-tour="new-dataset">New dataset</button>');
    expect(findAnchor("new-dataset")?.textContent).toBe("New dataset");
  });

  it("takes the rendered one of two elements sharing an id", () => {
    mount(
      '<nav hidden><a data-tour="nav-records" id="rail">Records</a></nav>' +
        '<nav><a data-tour="nav-records" id="tabs">Records</a></nav>',
    );
    expect(findAnchor("nav-records")?.id).toBe("tabs");
  });

  it("never matches by text or class", () => {
    mount('<button class="nav-records">nav-records</button>');
    expect(findAnchor("nav-records")).toBeNull();
  });

  it("is null when the only match is not rendered", () => {
    mount('<div hidden><a data-tour="nav-records" id="link">Records</a></div>');
    expect(findAnchor("nav-records")).toBeNull();
    expect(isRendered(byId("link"))).toBe(false);
  });
});

describe("anchorOf", () => {
  it("is the id of the anchor an event happened inside", () => {
    mount('<a data-tour="nav-records"><span id="icon">i</span></a>');
    expect(anchorOf(document.getElementById("icon"))).toBe("nav-records");
  });

  it("is null outside any anchor, and for a target that is not an element", () => {
    mount('<p id="plain">x</p>');
    expect(anchorOf(document.getElementById("plain"))).toBeNull();
    expect(anchorOf(window)).toBeNull();
    expect(anchorOf(null)).toBeNull();
  });
});

describe("waitForAnchor", () => {
  it("resolves at once for an anchor already there", async () => {
    mount('<a data-tour="nav-records">Records</a>');
    await expect(waitForAnchor("nav-records")).resolves.toBe(document.querySelector("a"));
  });

  it("resolves when the anchor is added", async () => {
    const waiting = waitForAnchor("late", { timeoutMs: 1000 });
    const late = document.createElement("button");
    late.dataset.tour = "late";
    document.body.append(late);
    await expect(waiting).resolves.toBe(late);
  });

  it("resolves when an anchor already present starts rendering", async () => {
    vi.useFakeTimers();
    mount('<div id="wrap" hidden><a data-tour="shown-later">x</a></div>');
    const waiting = waitForAnchor("shown-later", { timeoutMs: 3000 });
    document.getElementById("wrap")?.removeAttribute("hidden");
    await vi.advanceTimersByTimeAsync(150);
    await expect(waiting).resolves.toBe(document.querySelector("a"));
  });

  it("gives up with null after the timeout, so a tour never hangs", async () => {
    vi.useFakeTimers();
    const waiting = waitForAnchor("never", { timeoutMs: 3000 });
    await vi.advanceTimersByTimeAsync(2999);
    let settled = false;
    void waiting.then(() => {
      settled = true;
    });
    await Promise.resolve();
    expect(settled).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    await expect(waiting).resolves.toBeNull();
  });

  it("resolves null when aborted, before or during the wait", async () => {
    const early = new AbortController();
    early.abort();
    await expect(waitForAnchor("never", { signal: early.signal })).resolves.toBeNull();
    const later = new AbortController();
    const waiting = waitForAnchor("never", { signal: later.signal, timeoutMs: 10_000 });
    later.abort();
    await expect(waiting).resolves.toBeNull();
  });

  it("looks only inside the root it is given", async () => {
    mount('<section id="a"></section><section id="b"><i data-tour="inside-b">b</i></section>');
    const root = byId("a");
    await expect(waitForAnchor("inside-b", { root, timeoutMs: 20 })).resolves.toBeNull();
  });
});
