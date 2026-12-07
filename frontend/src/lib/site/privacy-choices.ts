/** A versioned, first-party choice for this browser. Unknown and expired choices are off. */
export const PRIVACY_COOKIE = "er_privacy_v1";
export const CHOICE_MAX_AGE = 180 * 24 * 60 * 60;
export const PRIVACY_CHANGED = "er-privacy-choice-changed";
export const DATASET_COOKIE_PREFIX = "er_last_ds_";

export function savedChoice(header: string): string {
  return (
    header
      .split(";")
      .map((item) => item.trim())
      .find((item) => item.startsWith(PRIVACY_COOKIE + "="))
      ?.slice(PRIVACY_COOKIE.length + 1) ?? ""
  );
}

export function allowsAnalytics(header: string): boolean {
  const choice = savedChoice(header).replace(/\+pages$/, "");
  return choice === "analytics" || choice === "both";
}

export function allowsDatasetMemory(header: string): boolean {
  const choice = savedChoice(header).replace(/\+pages$/, "");
  return choice === "dataset" || choice === "both";
}

/** A workspace analytics choice from an earlier release never opts into public page counts. */
export function allowsPageCounts(header: string): boolean {
  return ["essential+pages", "dataset+pages", "analytics+pages", "both+pages"].includes(
    savedChoice(header),
  );
}

export function browserCookies(): string {
  try {
    return typeof document === "undefined" ? "" : document.cookie;
  } catch {
    return "";
  }
}

function cookieAttributes(): string {
  return "; Path=/; SameSite=Lax" + (location.protocol === "https:" ? "; Secure" : "");
}

/** Remove cookies from earlier releases even when a returning visitor never opens settings. */
export function clearRememberedDatasets(): void {
  for (const item of browserCookies().split(";")) {
    const name = item.trim().split("=")[0];
    if (name?.startsWith(DATASET_COOKIE_PREFIX)) {
      document.cookie = name + "=; Max-Age=0" + cookieAttributes();
    }
  }
}

export function savePrivacyChoices(
  dataset: boolean,
  analytics: boolean,
  pageCounts: boolean,
): boolean {
  const workspace = dataset
    ? analytics
      ? "both"
      : "dataset"
    : analytics
      ? "analytics"
      : "essential";
  const choice = pageCounts ? workspace + "+pages" : workspace;
  try {
    if (!dataset || !allowsDatasetMemory(browserCookies())) clearRememberedDatasets();
    document.cookie =
      PRIVACY_COOKIE + "=" + choice + "; Max-Age=" + String(CHOICE_MAX_AGE) + cookieAttributes();
    const saved = savedChoice(browserCookies()) === choice;
    if (saved) window.dispatchEvent(new Event(PRIVACY_CHANGED));
    return saved;
  } catch {
    return false;
  }
}
