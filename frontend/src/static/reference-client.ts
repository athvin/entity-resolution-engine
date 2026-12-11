import { mountPrivacySettings } from "@/components/marketing/pages/privacy-settings";
import { ANALYTICS_HEADER } from "@/lib/site/analytics";
import {
  allowsAnalytics,
  allowsDatasetMemory,
  allowsPageCounts,
  browserCookies,
  PRIVACY_CHANGED,
  savedChoice,
  savePrivacyChoices,
} from "@/lib/site/privacy-choices";

function revealFragment() {
  let fragment: string;
  try {
    fragment = decodeURIComponent(location.hash.slice(1));
  } catch {
    return;
  }
  const target = document.getElementById(fragment);
  let current = target?.closest<HTMLDetailsElement>("details");
  if (!current) return;
  while (current) {
    current.open = true;
    current = current.parentElement?.closest<HTMLDetailsElement>("details");
  }
  target?.scrollIntoView();
}

const navigation = document.querySelector("header[data-testid='marketing-header']");
const menuSelector = "button[aria-expanded][aria-controls]";

function panelFor(button: HTMLButtonElement) {
  const id = button.getAttribute("aria-controls");
  const panel = id && document.getElementById(id);
  return panel && navigation?.contains(panel) ? panel : null;
}

function closeMenu(button: HTMLButtonElement) {
  const panel = panelFor(button);
  if (!panel) return;
  button.setAttribute("aria-expanded", "false");
  panel.hidden = true;
}

function showMenu(button: HTMLButtonElement) {
  const panel = panelFor(button);
  if (!panel || !navigation) return;
  const open = panel.hidden;
  for (const other of navigation.querySelectorAll<HTMLButtonElement>(menuSelector)) {
    if (!panelFor(other)?.contains(button)) closeMenu(other);
  }
  button.setAttribute("aria-expanded", String(open));
  panel.hidden = !open;
}

async function copyExample(button: HTMLButtonElement) {
  const example = button.closest(".docs-code");
  const code = example?.querySelector("pre code")?.textContent;
  const status = example?.querySelector("[role=status]");
  if (!code || !status) return;
  try {
    await navigator.clipboard.writeText(code);
    button.textContent = "Copied";
    status.textContent = "Example copied";
  } catch {
    status.textContent = "Copy unavailable. Select and copy the example text.";
  }
}

document.addEventListener("click", (event) => {
  if (!(event.target instanceof Element)) return;
  const menu = event.target.closest<HTMLButtonElement>(menuSelector);
  if (menu && navigation?.contains(menu)) {
    showMenu(menu);
  } else if (!navigation?.contains(event.target) && navigation) {
    for (const button of navigation.querySelectorAll<HTMLButtonElement>(menuSelector)) {
      closeMenu(button);
    }
  }
  const copy = event.target.closest<HTMLButtonElement>(".docs-code button");
  if (copy) void copyExample(copy);
});

document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || !navigation) return;
  const buttons = navigation.querySelectorAll<HTMLButtonElement>(
    "button[aria-expanded='true'][aria-controls]",
  );
  const button = buttons[buttons.length - 1];
  if (button) {
    closeMenu(button);
    button.focus();
  }
});

revealFragment();
window.addEventListener("hashchange", revealFragment);

const privacySettings = document.querySelector<HTMLFieldSetElement>("[data-privacy-settings]");
if (privacySettings) mountPrivacySettings(privacySettings);

const consent = document.querySelector<HTMLElement>("[aria-label='Website analytics preferences']");
let pageCounted = false;

function refreshPageCounts() {
  const cookie = browserCookies();
  if (consent) consent.hidden = Boolean(savedChoice(cookie));
  if (!document.documentElement.hasAttribute("data-page-countable") || !allowsPageCounts(cookie)) {
    pageCounted = false;
    return;
  }
  if (pageCounted) return;
  pageCounted = true;
  void fetch("/api/site-analytics", {
    method: "POST",
    headers: { [ANALYTICS_HEADER]: location.pathname },
    referrerPolicy: "no-referrer",
    keepalive: true,
  }).catch(() => undefined);
}

consent?.addEventListener("click", (event) => {
  if (!(event.target instanceof Element)) return;
  const button = event.target.closest<HTMLButtonElement>("[data-page-count-choice]");
  if (!button) return;
  const cookie = browserCookies();
  const saved = savePrivacyChoices(
    allowsDatasetMemory(cookie),
    allowsAnalytics(cookie),
    button.dataset.pageCountChoice === "allow",
  );
  const status = consent.querySelector<HTMLElement>("[data-page-count-status]");
  if (status) status.hidden = saved;
});
if (consent) {
  window.addEventListener(PRIVACY_CHANGED, refreshPageCounts);
  window.addEventListener("focus", refreshPageCounts);
  window.addEventListener("pageshow", refreshPageCounts);
  refreshPageCounts();
}
