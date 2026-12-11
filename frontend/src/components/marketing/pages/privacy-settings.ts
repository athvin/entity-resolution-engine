import {
  allowsAnalytics,
  allowsDatasetMemory,
  allowsPageCounts,
  browserCookies,
  savePrivacyChoices,
} from "@/lib/site/privacy-choices";

export function mountPrivacySettings(settings: HTMLFieldSetElement) {
  const dataset = settings.querySelector<HTMLInputElement>("[name=dataset]");
  const analytics = settings.querySelector<HTMLInputElement>("[name=analytics]");
  const pages = settings.querySelector<HTMLInputElement>("[name=pages]");
  const status = settings.querySelector<HTMLElement>("[role=status]");
  if (!dataset || !analytics || !status) return;

  const events = new AbortController();
  const options = { signal: events.signal };
  const readChoices = () => {
    const cookies = browserCookies();
    dataset.checked = allowsDatasetMemory(cookies);
    analytics.checked = allowsAnalytics(cookies);
    if (pages) pages.checked = allowsPageCounts(cookies);
    status.textContent = "";
  };
  readChoices();
  settings.disabled = false;

  settings.addEventListener(
    "change",
    () => {
      status.textContent = "";
    },
    options,
  );
  settings.addEventListener(
    "click",
    (event) => {
      if (!(event.target instanceof Element)) return;
      const button = event.target.closest<HTMLButtonElement>("[data-privacy-action]");
      if (!button) return;
      const keepChoices = button.dataset.privacyAction === "save";
      const saved = savePrivacyChoices(
        keepChoices && dataset.checked,
        keepChoices && analytics.checked,
        keepChoices && (pages?.checked ?? allowsPageCounts(browserCookies())),
      );
      readChoices();
      status.textContent = saved
        ? "Your choices have been saved in this browser."
        : "Your browser could not save that choice. Check your browser’s cookie settings.";
    },
    options,
  );
  window.addEventListener("pageshow", readChoices, options);
  window.addEventListener("focus", readChoices, options);
  return () => {
    events.abort();
  };
}
