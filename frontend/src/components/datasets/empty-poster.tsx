import { ArrowRight } from "lucide-react";

/** Three ways one company arrives, from three systems, as a first-time reader would meet them. */
const ARRIVALS = [
  { system: "crm", name: "Meridian Supply Ltd" },
  { system: "billing", name: "MERIDIAN SUPPLY" },
  { system: "erp", name: "Meridian Supply Limited" },
] as const;

/**
 * What a dataset is for, drawn once, for the empty datasets screen: three
 * versions of one company from three systems, and the one golden record a
 * dataset makes of them. A still picture (motion.md: nothing moves when a
 * screen first loads), decorative and hidden from assistive tech, because the
 * sentence below it already says what to do. The company is the fictional one
 * the marketing site follows (Meridian Supply), never customer data.
 */
export function EmptyDatasetsPoster() {
  return (
    <div
      aria-hidden="true"
      className="mx-auto flex w-full max-w-lg flex-col items-center gap-3 sm:flex-row sm:gap-4"
      data-testid="datasets-empty-poster"
    >
      <ul className="flex w-full flex-col gap-1.5 sm:w-auto sm:flex-1">
        {ARRIVALS.map((arrival) => (
          <li
            key={arrival.system}
            className="bg-background border-border flex items-baseline justify-between gap-3 rounded-md border px-3 py-1.5 text-left"
          >
            <span className="text-foreground truncate text-xs">{arrival.name}</span>
            <span className="text-muted-foreground shrink-0 font-mono text-[10px] uppercase">
              {arrival.system}
            </span>
          </li>
        ))}
      </ul>
      <ArrowRight className="text-muted-foreground size-4 shrink-0 rotate-90 sm:rotate-0" />
      <div className="border-brand bg-card w-full rounded-md border px-3 py-2 text-left sm:w-auto sm:flex-1">
        <p className="text-brand-ink font-mono text-[10px] tracking-wide uppercase">
          Golden record
        </p>
        <p className="text-foreground text-sm font-medium">Meridian Supply</p>
        <p className="text-muted-foreground text-xs">3 source records · every value traced</p>
      </div>
    </div>
  );
}
