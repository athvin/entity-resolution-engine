/** A versioned, first-party choice for this browser. Unknown and expired choices are off. */
export const PRIVACY_COOKIE = "er_privacy_v1";
export const CHOICE_MAX_AGE = 180 * 24 * 60 * 60;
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
  const choice = savedChoice(header);
  return choice === "analytics" || choice === "both";
}

export function allowsDatasetMemory(header: string): boolean {
  const choice = savedChoice(header);
  return choice === "dataset" || choice === "both";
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

export function savePrivacyChoices(dataset: boolean, analytics: boolean): boolean {
  const choice = dataset ? (analytics ? "both" : "dataset") : analytics ? "analytics" : "essential";
  try {
    if (!dataset || !allowsDatasetMemory(browserCookies())) clearRememberedDatasets();
    document.cookie =
      PRIVACY_COOKIE + "=" + choice + "; Max-Age=" + String(CHOICE_MAX_AGE) + cookieAttributes();
    return savedChoice(browserCookies()) === choice;
  } catch {
    return false;
  }
}
