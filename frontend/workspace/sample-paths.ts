// Vite emits these samples beside this release's other workspace assets.
export const SAMPLE_PATHS = {
  account: new URL("../public/samples/meridian-sample-account.csv", import.meta.url).href,
  person: new URL("../public/samples/meridian-sample-person.csv", import.meta.url).href,
} as const;
