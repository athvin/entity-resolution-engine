import type { ResolutionScene } from "./solutions-content";
import {
  MERIDIAN_ENTITY,
  MERIDIAN_GOLDEN,
  MERIDIAN_NAME,
  MERIDIAN_SOURCES,
} from "../scene/meridian";

/**
 * The resolution figures on /faq and /contact: Meridian Supply's three source
 * records, read from `scene/meridian.ts` so the names and phone numbers here
 * cannot disagree with the home story's or the matching scene's. Fictional,
 * like every record on the site.
 */
function meridianRecords(): ResolutionScene["records"] {
  const [a, b, c] = MERIDIAN_SOURCES;
  const card = (source: (typeof MERIDIAN_SOURCES)[number]) => ({
    source: source.label,
    name: source.raw.name,
    label: "Phone",
    value: source.raw.phone,
  });
  return [card(a), card(b), card(c)];
}

/** The golden record's phone, as the survivorship scene chose it. */
const GOLDEN_PHONE = MERIDIAN_GOLDEN.find((row) => row.field === "Phone")?.value ?? "";

/** /faq: every answer on the page is about this one picture. */
export const FAQ_SCENE: ResolutionScene = {
  records: meridianRecords(),
  resolved: { entity: MERIDIAN_ENTITY, name: MERIDIAN_NAME, label: "Phone", value: GOLDEN_PHONE },
  sentence:
    "Most questions below come back to this: three records of one company, from three systems, resolved into one golden record that keeps every source.",
};

/** /contact: what to bring to a demo. */
export const CONTACT_SCENE: ResolutionScene = {
  records: meridianRecords(),
  resolved: { entity: MERIDIAN_ENTITY, name: MERIDIAN_NAME, label: "Phone", value: GOLDEN_PHONE },
  arrow: "your sample → one",
  sentence:
    "Bring a sample like this, a few versions of the same customers from your systems, and we will show you the records they resolve into.",
};
