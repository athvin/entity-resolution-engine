import { PRICING_CONFIG as CONFIG } from "@/lib/pricing/config";

/**
 * Where a record count sits on a ruler of equal-width tiers: the tier's index
 * plus how far into that tier it is, as a share of the whole ruler. Above the
 * largest tier it is the ruler's end. Shared by /pricing's records figure and
 * the home page's price, so both put a count in the same place.
 */
export function rulerPosition(records: number): number {
  const tiers = CONFIG.tiers;
  const index = tiers.findIndex((tier) => records <= tier.maxRecords);
  if (index < 0) return 1;
  const floor = index === 0 ? 0 : (tiers[index - 1]?.maxRecords ?? 0);
  const within = (records - floor) / ((tiers[index]?.maxRecords ?? records) - floor);
  return (index + within) / tiers.length;
}
