import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { Metadata } from "next";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import AboutPage, { metadata as aboutMeta } from "@/app/(marketing)/about/page";
import BlogPostPage, {
  generateMetadata as postMeta,
  generateStaticParams as blogParams,
} from "@/app/(marketing)/blog/[slug]/page";
import BlogPage, { metadata as blogMeta } from "@/app/(marketing)/blog/page";
import ContactPage, { metadata as contactMeta } from "@/app/(marketing)/contact/page";
import FaqPage, { metadata as faqMeta } from "@/app/(marketing)/faq/page";
import DataPrepPage, { metadata as dataPrepMeta } from "@/app/(marketing)/features/data-prep/page";
import GoldenPage, { metadata as goldenMeta } from "@/app/(marketing)/features/golden-records/page";
import MatchingPage, { metadata as matchingMeta } from "@/app/(marketing)/features/matching/page";
import ReviewPage, { metadata as reviewMeta } from "@/app/(marketing)/features/review/page";
import IntegrationsPage, {
  metadata as integrationsMeta,
} from "@/app/(marketing)/integrations/page";
import PrivacyPage, { metadata as privacyMeta } from "@/app/(marketing)/legal/privacy/page";
import TermsPage, { metadata as termsMeta } from "@/app/(marketing)/legal/terms/page";
import ProductPage, { metadata as productMeta } from "@/app/(marketing)/product/page";
import ArticlePage, {
  generateMetadata as articleMeta,
  generateStaticParams,
} from "@/app/(marketing)/resources/[slug]/page";
import ResourcesPage, { metadata as resourcesMeta } from "@/app/(marketing)/resources/page";
import SecurityPage, { metadata as securityMeta } from "@/app/(marketing)/security/page";
import SolutionsPage, { metadata as solutionsMeta } from "@/app/(marketing)/solutions/page";
import { MarketingFooter } from "@/components/marketing/marketing-footer";
import { MarketingHeader } from "@/components/marketing/marketing-header";
import { MarketingNav } from "@/components/marketing/marketing-nav";
import { POSTS } from "@/components/marketing/pages/blog-content";
import CookiesPage, { metadata as cookiesMeta } from "@/app/(marketing)/legal/cookies/page";
import RefundsPage, { metadata as refundsMeta } from "@/app/(marketing)/legal/refunds/page";
import { formatPostDate } from "@/components/marketing/pages/post-date";
import { FAQ_ITEMS } from "@/components/marketing/pages/faq-content";
import { validateContact } from "@/components/marketing/pages/contact-form";
import {
  allLinkedHrefs,
  FOOTER_COLUMNS,
  HEADER_LINKS,
  isCurrent,
} from "@/components/marketing/site-links";
import {
  MARKETING_PATHS,
  MARKETING_PUBLIC_PATHS,
  MARKETING_UNLISTED_PATHS,
} from "@/lib/site/routes";

const pathname = vi.hoisted(() => ({ current: "/product", search: "" }));
const router = vi.hoisted(() => ({ prefetch: vi.fn() }));
vi.mock("next/navigation", () => ({
  usePathname: () => pathname.current,
  useSearchParams: () => new URLSearchParams(pathname.search),
  useRouter: () => router,
  notFound: () => {
    throw new Error("notFound");
  },
}));

const PAGES: [string, () => React.ReactElement, Metadata][] = [
  ["/product", ProductPage, productMeta],
  ["/features/data-prep", DataPrepPage, dataPrepMeta],
  ["/features/matching", MatchingPage, matchingMeta],
  ["/features/review", ReviewPage, reviewMeta],
  ["/features/golden-records", GoldenPage, goldenMeta],
  ["/solutions", SolutionsPage, solutionsMeta],
  ["/integrations", IntegrationsPage, integrationsMeta],
  ["/security", SecurityPage, securityMeta],
  ["/faq", FaqPage, faqMeta],
  ["/resources", ResourcesPage, resourcesMeta],
  ["/about", AboutPage, aboutMeta],
  ["/contact", ContactPage, contactMeta],
];

describe("the content pages", () => {
  it.each(PAGES)("%s renders one h1 and declares its own canonical URL", (path, Page, meta) => {
    render(<Page />);
    expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
    expect(meta.alternates?.canonical).toBe(path);
    expect(meta.openGraph?.url).toBe(path);
    expect(meta.description).toBeTruthy();
    expect(meta.robots).toBeUndefined();
    expect(MARKETING_PATHS).toContain(path);
  });

  it("gives every page a unique title and description", () => {
    const titles = PAGES.map(([, , m]) => m.title as string);
    const descriptions = PAGES.map(([, , m]) => String(m.description));
    expect(new Set(titles).size).toBe(titles.length);
    expect(new Set(descriptions).size).toBe(descriptions.length);
  });

  it("keeps the unreviewed legal pages noindex and unlisted, with their text filled in", () => {
    for (const [path, Page, meta, updated] of [
      // All four moved together on 8 December, when privacy gained the
      // product-update email purpose (#1847).
      ["/legal/privacy", PrivacyPage, privacyMeta, "8 December 2026"],
      ["/legal/terms", TermsPage, termsMeta, "8 December 2026"],
      ["/legal/cookies", CookiesPage, cookiesMeta, "8 December 2026"],
      ["/legal/refunds", RefundsPage, refundsMeta, "8 December 2026"],
    ] as const) {
      const { unmount } = render(<Page />);
      expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
      expect(document.body).toHaveTextContent(`Last updated ${updated}`);
      expect(document.body).not.toHaveTextContent("TODO");
      expect(meta.robots).toEqual({ index: false, follow: true });
      expect(MARKETING_UNLISTED_PATHS).toContain(path);
      unmount();
    }
  });

  it("gives visitors a direct privacy contact and explains the current payment status", () => {
    const { unmount } = render(<PrivacyPage />);
    expect(screen.getByText(/DupeZero is based in Miami, Florida/)).toBeVisible();
    expect(screen.getByRole("link", { name: "info@dupezero.com" })).toHaveAttribute(
      "href",
      "mailto:info@dupezero.com",
    );
    unmount();
    render(<RefundsPage />);
    expect(screen.getByText(/does not currently accept payments/i)).toBeVisible();
    expect(screen.getByText(/we plan to use stripe/i)).toBeVisible();
    expect(screen.getByRole("link", { name: "pricing page" })).toHaveAttribute("href", "/pricing");
    expect(screen.getByRole("link", { name: "info@dupezero.com" })).toHaveAttribute(
      "href",
      "mailto:info@dupezero.com",
    );
  });

  it("states the product-update email purpose, and where to stop it (#1847)", () => {
    render(<PrivacyPage />);
    const use = document.getElementById("use");
    expect(use).toHaveTextContent(
      "With your permission, to email you product updates. You can stop at any time in Settings.",
    );
    expect(document.getElementById("collect")).toHaveTextContent(
      "Whether you asked us to email you product updates, and when you chose.",
    );
  });

  it("publishes every article in full at an indexed path", async () => {
    for (const { slug } of generateStaticParams()) {
      const params = Promise.resolve({ slug });
      const meta = await articleMeta({ params });
      expect(meta.robots).toBeUndefined();
      expect(MARKETING_PATHS).toContain(`/resources/${slug}`);
      const { unmount } = render(await ArticlePage({ params }));
      expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
      expect(screen.getAllByRole("heading", { level: 2 }).length).toBeGreaterThanOrEqual(4);
      expect(document.body).not.toHaveTextContent("TODO");
      unmount();
    }
    expect(await articleMeta({ params: Promise.resolve({ slug: "nope" }) })).toEqual({});
    await expect(ArticlePage({ params: Promise.resolve({ slug: "nope" }) })).rejects.toThrow(
      "notFound",
    );
  });

  it("publishes FAQ structured data matching the visible questions", () => {
    const { container } = render(<FaqPage />);
    // The page also carries a BreadcrumbList; pick the FAQPage block.
    const blocks = [...container.querySelectorAll('script[type="application/ld+json"]')].map(
      (s) => JSON.parse(s.textContent) as Record<string, unknown>,
    );
    const data = blocks.find((b) => b["@type"] === "FAQPage") as {
      mainEntity: { name: string; acceptedAnswer: { text: string } }[];
    };
    expect(data.mainEntity.map((q) => q.name)).toEqual(FAQ_ITEMS.map((i) => i.q));
    for (const item of FAQ_ITEMS) {
      expect(screen.getByText(item.q)).toBeInTheDocument();
      expect(screen.getByText(item.a, { exact: false })).toBeInTheDocument();
    }
  });
});

describe("navigation", () => {
  beforeEach(() => {
    pathname.current = "/product";
  });

  it("links every marketing page from the header or the footer", () => {
    const linked = allLinkedHrefs();
    // Articles are linked from the /resources index rather than the header or footer.
    // Articles and posts are linked from their index pages, not the header or footer.
    const fromIndex = (p: string) => p.startsWith("/resources/") || p.startsWith("/blog/");
    for (const path of MARKETING_PATHS.filter((p) => p !== "/" && !fromIndex(p))) {
      expect(linked, path).toContain(path);
    }
    for (const href of linked) expect(MARKETING_PUBLIC_PATHS).toContain(href.split(/[?#]/)[0]);
  });

  it("keeps the header to five items, with How it works inside Product", () => {
    render(<MarketingNav />);
    const nav = screen.getAllByRole("navigation", { name: "Main navigation" })[0];
    if (!nav) throw new Error("no main navigation");
    expect(within(nav).queryByRole("link", { name: "How it works" })).toBeNull();
    expect(HEADER_LINKS.map((l) => l.label)).toEqual([
      "Product",
      "Solutions",
      "Resources",
      "Pricing",
      "Contact",
    ]);
  });

  it("claims writeback for Salesforce only, and export and webhooks for every other system", () => {
    // Owner decision 2026-12-02 (#1519), replacing the 2026-11-20 claim that
    // clean records go back to every system: only the Salesforce write path is
    // built (docs/feature-inventory.md).
    for (const Page of [ProductPage, IntegrationsPage, GoldenPage, FaqPage]) {
      const { unmount } = render(<Page />);
      expect(document.body).toHaveTextContent(/back into (your )?Salesforce|back to your org/i);
      expect(document.body).toHaveTextContent(/webhook/i);
      expect(document.body).not.toHaveTextContent(/back to the systems (they|it) came from/i);
      expect(document.body).not.toHaveTextContent(/does not connect|change records in it/i);
      unmount();
    }
  });

  it("fetches a dropdown's pages when the reader points at it, once (#1621)", () => {
    router.prefetch.mockClear();
    render(<MarketingNav />);
    const button = screen.getByTestId("marketing-nav-product");
    fireEvent.pointerEnter(button);
    fireEvent.focus(button);
    const fetched = router.prefetch.mock.calls.map(([href]) => href as string);
    expect(fetched).toEqual([
      "/product",
      "/features/data-prep",
      "/features/matching",
      "/features/review",
      "/features/golden-records",
      "/integrations",
    ]);
    // Fragments are dropped: Resources' ROI calculator is a section of /pricing.
    router.prefetch.mockClear();
    fireEvent.pointerEnter(screen.getByTestId("marketing-nav-resources"));
    expect(router.prefetch.mock.calls.map(([href]) => href as string)).toContain("/pricing");
    expect(router.prefetch.mock.calls.flat().join(" ")).not.toContain("#");
  });

  it("says 'written back' only about Salesforce, including inside the scenes (#1620)", () => {
    // The page-level check above reads the whole body, so a scene row such as
    // "Other systems — written back" passed it as long as the copy elsewhere
    // named Salesforce. Judge each claim by the smallest block that makes it.
    for (const Page of [ProductPage, IntegrationsPage, GoldenPage, FaqPage]) {
      const { container, unmount } = render(<Page />);
      const claims = Array.from(
        container.querySelectorAll("li, p, dd, td, figcaption, h2, h3, h4"),
      ).filter((el) => /\bwrit(?:ten|es?) back\b/i.test(el.textContent));
      for (const el of claims) {
        expect(el.textContent, `${Page.name}: "${el.textContent}"`).toMatch(/Salesforce|your org/i);
      }
      unmount();
    }
  });

  it("puts the step-by-step walkthrough on the Product page", () => {
    render(<ProductPage />);
    expect(document.getElementById("how-it-works")).not.toBeNull();
    expect(screen.getByRole("link", { name: "See how it works" })).toHaveAttribute(
      "href",
      "#how-it-works",
    );
    expect(document.body).not.toHaveTextContent(/works from CSV|does not connect/i);
  });

  it("lists Overview, Data Prep, Matching, Review, Golden Records and Integrations under Product", () => {
    pathname.current = "/features/review";
    render(<MarketingNav />);
    const button = screen.getByTestId("marketing-nav-product");
    const panel = screen.getByTestId("marketing-nav-product-panel");
    expect(button.className).toContain("font-semibold");
    fireEvent.click(button);
    expect(
      within(panel)
        .getAllByRole("link")
        .map((l) => [l.textContent, l.getAttribute("href")]),
    ).toEqual([
      ["Overview", "/product"],
      ["Data Prep", "/features/data-prep"],
      ["Matching", "/features/matching"],
      ["Review", "/features/review"],
      ["Golden Records", "/features/golden-records"],
      ["Integrations", "/integrations"],
    ]);
    expect(within(panel).getByRole("link", { name: "Review" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    // One plain list: no group heading.
    expect(within(panel).queryByText(/^by /i)).toBeNull();
  });

  it("groups Docs, Blog and the ROI calculator under Resources", () => {
    pathname.current = "/blog";
    render(<MarketingNav />);
    const button = screen.getByTestId("marketing-nav-resources");
    const panel = screen.getByTestId("marketing-nav-resources-panel");
    expect(panel).not.toBeVisible();
    // The current page is inside the dropdown, so its button carries the weight.
    expect(button.className).toContain("font-semibold");
    fireEvent.click(button);
    expect(panel).toBeVisible();
    expect(within(panel).getByRole("link", { name: "Docs" })).toHaveAttribute("href", "/docs");
    expect(within(panel).getByRole("link", { name: "Blog" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(within(panel).getByRole("link", { name: "ROI calculator" })).toHaveAttribute(
      "href",
      "/pricing#roi",
    );
    expect(within(panel).getByRole("link", { name: "All resources" })).toHaveAttribute(
      "href",
      "/resources",
    );
    // Escape returns focus to this dropdown's button, not the Solutions one.
    fireEvent.keyDown(document, { key: "Escape" });
    expect(panel).not.toBeVisible();
    expect(button).toHaveFocus();
  });

  it("marks the current page, including a section's sub-pages", () => {
    expect(isCurrent("/product", "/product")).toBe(true);
    expect(isCurrent("/resources", "/resources/matching-rules-explained")).toBe(true);
    expect(isCurrent("/", "/product")).toBe(false);
    expect(isCurrent("/", "/")).toBe(true);
    expect(isCurrent("/pricing", "/pricingx")).toBe(false);
    expect(isCurrent("/pricing#roi", "/pricing")).toBe(false);

    render(<MarketingNav />);
    // Product is a dropdown: its button takes the weight, and Overview is the current link.
    expect(screen.getByTestId("marketing-nav-product").className).toContain("font-semibold");
    expect(screen.getByTestId("marketing-nav-overview")).toHaveAttribute("aria-current", "page");
    expect(screen.getByTestId("marketing-nav-docs")).not.toHaveAttribute("aria-current");
  });

  it("opens and closes the small-screen menu", () => {
    render(<MarketingNav />);
    const button = screen.getByTestId("marketing-menu-button");
    const panel = screen.getByTestId("marketing-menu-panel");
    expect(button).toHaveAttribute("aria-expanded", "false");
    expect(panel).not.toBeVisible();

    fireEvent.click(button);
    expect(button).toHaveAttribute("aria-expanded", "true");
    expect(panel).toBeVisible();
    expect(within(panel).getByTestId("marketing-menu-product").className).toContain(
      "font-semibold",
    );

    fireEvent.keyDown(document, { key: "Escape" });
    expect(button).toHaveAttribute("aria-expanded", "false");
    expect(button).toHaveFocus();

    fireEvent.click(button);
    fireEvent.click(document.body);
    expect(button).toHaveAttribute("aria-expanded", "false");
  });

  it("offers Login and Book a demo in the header, and no theme control", () => {
    render(<MarketingHeader />);
    expect(screen.getByTestId("marketing-cta-header")).toHaveTextContent("Login");
    expect(screen.getByTestId("marketing-cta-header")).toHaveAttribute("href", "/app");
    expect(screen.getByTestId("marketing-cta-demo")).toHaveTextContent("Book a demo");
    expect(screen.getByTestId("marketing-cta-demo")).toHaveAttribute("href", "/contact");
    expect(screen.queryByRole("button", { name: /mode|theme/i })).toBeNull();
    // Below 640px the header's Login button is hidden; the menu carries it.
    expect(screen.getByTestId("marketing-menu-login")).toHaveAttribute("href", "/app");
    // The wordmark at every width: no icon-only logo variant any more.
    const logos = [...screen.getByTestId("marketing-logo").querySelectorAll("img")];
    expect(logos.map((img) => img.getAttribute("src"))).toEqual([
      expect.stringContaining("dupezero-logo-on-dark"),
    ]);
    // The Menu button keeps its name when its label is visually hidden on phones.
    expect(screen.getByRole("button", { name: "Menu" })).toBeInTheDocument();
  });

  it("renders the footer's columns and keeps Sign in", () => {
    render(<MarketingFooter />);
    const footer = screen.getByTestId("marketing-footer");
    for (const col of FOOTER_COLUMNS) {
      const nav = within(footer).getByRole("navigation", { name: `${col.heading} links` });
      expect(within(nav).getAllByRole("link")).toHaveLength(col.links.length);
    }
    expect(within(footer).getByRole("link", { name: "Sign in" })).toHaveAttribute("href", "/app");
  });
});

describe("the contact form", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    pathname.search = "";
  });
  it("publishes a direct link to each monitored inbox with intake disabled", () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(Response.json({ enabled: false })));
    render(<ContactPage />);
    expect(screen.queryByTestId("contact-form")).toBeNull();
    expect(screen.getByRole("link", { name: "info@dupezero.com" })).toHaveAttribute(
      "href",
      "mailto:info@dupezero.com",
    );
    const support = screen.getByRole("region", { name: "Product and account support" });
    expect(support).toHaveAttribute("id", "support");
    expect(within(support).getByRole("link", { name: "support@dupezero.com" })).toHaveAttribute(
      "href",
      "mailto:support@dupezero.com",
    );
  });
  it("validates name, email and message length", () => {
    expect(validateContact({ name: "", email: "", message: "" })).toEqual({
      name: "Enter your name.",
      email: "Enter your work email.",
    });
    expect(validateContact({ name: "A", email: "not-an-email", message: "" }).email).toMatch(
      /like name@company.com/,
    );
    expect(validateContact({ name: "A", email: "a@b.co", message: "x".repeat(2_001) })).toEqual({
      message: "Keep the message under 2,000 characters.",
    });
    expect(validateContact({ name: "A", email: "a@b.co", message: "hi" })).toEqual({});
  });

  it("shows errors inline and focuses the first one", async () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(Response.json({ enabled: true })));
    render(<ContactPage />);
    fireEvent.click(await screen.findByTestId("contact-submit"));
    const name = screen.getByTestId("contact-name");
    expect(name).toHaveAttribute("aria-invalid", "true");
    expect(name).toHaveFocus();
    expect(screen.getByText("Enter your work email.")).toBeInTheDocument();
    expect(screen.getByTestId("contact-status")).toHaveTextContent("");
  });

  it("sends nothing until the visitor agrees to be contacted, and links the privacy policy", async () => {
    const request = vi.fn<typeof fetch>().mockResolvedValueOnce(Response.json({ enabled: true }));
    vi.stubGlobal("fetch", request);
    render(<ContactPage />);
    const form = await screen.findByTestId<HTMLFormElement>("contact-form");
    expect(within(form).getByRole("link", { name: "privacy policy" })).toHaveAttribute(
      "href",
      "/legal/privacy",
    );
    const consent = within(form).getByRole("checkbox", { name: /contacted about this enquiry/ });
    expect(consent).not.toBeChecked();
    fireEvent.change(screen.getByTestId("contact-name"), { target: { value: "Sam" } });
    fireEvent.change(screen.getByTestId("contact-email"), { target: { value: "sam@co.com" } });
    fireEvent.click(within(form).getByRole("button", { name: "Send message" }));
    expect(consent).toHaveFocus();
    expect(consent).toHaveAttribute("aria-invalid", "true");
    expect(screen.getByText("Agree to be contacted so we can reply.")).toBeInTheDocument();
    // Only the availability probe went out: no submission without consent.
    expect(request).toHaveBeenCalledTimes(1);
  });

  it("preserves a failed support draft, retries with the same ID, and shows a receipt", async () => {
    pathname.search = "topic=support";
    const request = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(Response.json({ enabled: true }))
      .mockResolvedValueOnce(new Response(null, { status: 503 }))
      .mockImplementationOnce((_url, init) => {
        if (typeof init?.body !== "string") throw new Error("Expected a JSON submission");
        const payload = JSON.parse(init.body) as { id: string };
        return Promise.resolve(Response.json({ receipt: payload.id }, { status: 202 }));
      });
    vi.stubGlobal("fetch", request);
    render(<ContactPage />);
    const send = await screen.findByRole("button", { name: "Send message" });
    expect(screen.getByRole("combobox", { name: "Topic" })).toHaveValue("support");
    fireEvent.change(screen.getByTestId("contact-name"), { target: { value: "Sam" } });
    fireEvent.change(screen.getByTestId("contact-email"), { target: { value: "sam@co.com" } });
    fireEvent.change(screen.getByTestId("contact-message"), {
      target: { value: "An API question" },
    });
    fireEvent.click(screen.getByRole("checkbox", { name: /contacted about this enquiry/ }));
    fireEvent.click(send);
    await screen.findByText(/could not be confirmed/);
    expect(screen.getByTestId("contact-message")).toHaveValue("An API question");
    fireEvent.click(send);
    await screen.findByText(/We received your message/);
    const firstBody = request.mock.calls[1]?.[1]?.body;
    if (typeof firstBody !== "string") throw new Error("Expected a JSON submission");
    const first = JSON.parse(firstBody) as { id: string; topic: string };
    expect(first.topic).toBe("support");
    expect(request.mock.calls[2]?.[1]?.body).toBe(firstBody);
    expect(screen.getByTestId("contact-status")).toHaveTextContent(first.id);
    expect(screen.getByTestId("contact-message")).toHaveValue("");
  });
});

describe("the blog", () => {
  it("lists every post and renders each one in full at an indexed path", async () => {
    render(<BlogPage />);
    for (const post of POSTS) {
      expect(screen.getByText(post.title)).toBeInTheDocument();
    }
    expect(blogMeta.alternates?.canonical).toBe("/blog");
    cleanup();

    for (const { slug } of blogParams()) {
      expect(MARKETING_PATHS).toContain(`/blog/${slug}`);
      const params = Promise.resolve({ slug });
      const meta = await postMeta({ params });
      expect(meta.robots).toBeUndefined();
      const { unmount } = render(await BlogPostPage({ params }));
      expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
      expect(document.body).toHaveTextContent("20 November 2026");
      expect(document.body).not.toHaveTextContent("TODO");
      unmount();
    }
    await expect(BlogPostPage({ params: Promise.resolve({ slug: "nope" }) })).rejects.toThrow(
      "notFound",
    );
  });

  it("formats post dates in UTC", () => {
    expect(formatPostDate("2026-01-01")).toBe("1 January 2026");
  });
});
