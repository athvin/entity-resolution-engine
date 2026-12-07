"use client";

import { usePathname, useRouter } from "next/navigation";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";

import type { OrgRole } from "@/lib/auth/types";
import {
  ANCHOR_TIMEOUT_MS,
  anchorOf,
  findAnchor,
  isRendered,
  waitForAnchor,
} from "@/lib/tour/anchors";
import {
  announcement,
  back,
  clickTargets,
  currentStep,
  isWaiting,
  jumpTo,
  markDone,
  next,
  routeReached,
  skipCurrent,
  startRun,
  applyPrepared,
  withSteps,
  type Moved,
  type TourRun,
} from "@/lib/tour/machine";
import type { TourContext, TourDefinition, TourInput, TourProgress } from "@/lib/tour/types";
import { useDatasetSlug } from "@/lib/use-dataset-slug";
import { TourOverlay } from "./tour-overlay";

/**
 * The tour engine (#1405): mounted once in the app shell, it runs one tour at
 * a time across every page of the org.
 *
 * - **It follows the reader.** A step with a route navigates there and then
 *   waits for its anchor; a step whose anchor is not on screen within about
 *   three seconds says so and offers Next or Skip, so a tour never hangs.
 * - **Next can wait** for a click, a route or a server condition, and then
 *   says "Done — next".
 * - **Progress is reported, not stored here.** `onProgress` hears every step
 *   change, the finish and an exit part-way; #1404 writes those to the
 *   reader's row for this workspace, and starts a run `at` its `last_step`.
 */

/** Where the step's anchor stands. `none` is a step without one, centred by
 * design rather than because something is missing. */
export type AnchorState =
  | { kind: "pending" }
  | { kind: "navigating" }
  | { kind: "found"; element: HTMLElement }
  | { kind: "missing" }
  | { kind: "none" };

export interface TourApi {
  /** The tours this deployment can run, by id. */
  tours: ReadonlyMap<string, TourDefinition>;
  /** The tour on screen, if any. */
  active: { tourId: string; stepId: string } | null;
  /** Start a tour, at the step called `at` when given (resume). False when
   * the tour is unknown or has no step for this reader. */
  start: (tourId: string, options?: { at?: string | null | undefined }) => boolean;
  exit: () => void;
}

const TourApiContext = createContext<TourApi | null>(null);

/** The engine, or `null` where tours are switched off (`ERWEB_TOURS_ENABLED`)
 * and no provider is mounted. A caller renders no tour entry point then. */
export function useTour(): TourApi | null {
  return useContext(TourApiContext);
}

export interface TourProviderProps {
  org: string;
  role: OrgRole | null;
  tours: ReadonlyMap<string, TourDefinition>;
  onProgress?: ((progress: TourProgress) => void) | undefined;
  /** How long a step waits for its anchor. A test seam; 3s otherwise. */
  anchorTimeoutMs?: number | undefined;
  children: React.ReactNode;
}

const stepKeyOf = (run: TourRun) => `${run.tour.id}:${String(run.index)}`;

export function TourProvider({
  org,
  role,
  tours,
  onProgress,
  anchorTimeoutMs = ANCHOR_TIMEOUT_MS,
  children,
}: TourProviderProps) {
  const router = useRouter();
  const pathname = usePathname();
  const ds = useDatasetSlug();
  const context = useMemo<TourContext>(
    () => ({ org, ds, role, pathname }),
    [org, ds, role, pathname],
  );
  const contextRef = useRef(context);
  contextRef.current = context;
  const progressRef = useRef(onProgress);
  progressRef.current = onProgress;

  const [run, setRun] = useState<TourRun | null>(null);
  const [anchor, setAnchor] = useState<{ key: string; state: AnchorState } | null>(null);
  /** Bumped to look for the anchor again after it left the page. */
  const [relocate, setRelocate] = useState(0);
  /** The step whose `skipIf` has been checked and did not hold. */
  const [checked, setChecked] = useState<string | null>(null);
  const returnFocus = useRef<HTMLElement | null>(null);
  /** The tour whose steps are being prepared, so a second start or an exit
   * can call it off. */
  const preparing = useRef<AbortController | null>(null);
  /** The step whose route has been decided, and where it sent the reader
   * (`null` once they are there, or when it sent them nowhere). Decided once,
   * on entering the step: a reader who then moves on (the source wizard
   * taking them to their run) is followed, never pulled back. */
  const routed = useRef<{ key: string; awaiting: string | null } | null>(null);

  const runRef = useRef(run);
  runRef.current = run;

  const stepKey = run ? stepKeyOf(run) : null;
  const step = run ? currentStep(run) : null;
  // A step without `skipIf` is shown in the same render that reaches it, so
  // the coachmark stays mounted (and keeps focus) from one step to the next.
  const shown = step !== null && (!step.skipIf || checked === stepKey);

  const report = useCallback((current: TourRun, event: TourProgress["event"]) => {
    progressRef.current?.({
      tourId: current.tour.id,
      version: current.tour.version,
      event,
      lastStep: currentStep(current).id,
    });
  }, []);

  const close = useCallback(() => {
    preparing.current?.abort();
    preparing.current = null;
    setRun(null);
    setAnchor(null);
    setChecked(null);
    routed.current = null;
    const target = returnFocus.current;
    returnFocus.current = null;
    if (target?.isConnected) target.focus({ preventScroll: true });
  }, []);

  const apply = useCallback(
    (moved: Moved) => {
      if (moved.kind === "finished") {
        report(moved.run, "completed");
        close();
        return;
      }
      setRun(moved.run);
    },
    [close, report],
  );

  /** A step's completion held. Marks it done, and moves on at once when the
   * step asks to (`advance: "auto"`): its completing click has taken the
   * reader to where the next step already is. */
  const complete = useCallback(
    (stepId: string) => {
      const current = runRef.current;
      if (!current) return;
      const marked = markDone(current, stepId);
      if (marked === current) return;
      const onScreen = currentStep(marked);
      if (onScreen.id === stepId && onScreen.advance === "auto") {
        apply(next(marked, "pointer"));
        return;
      }
      setRun(marked);
    },
    [apply],
  );

  const start = useCallback<TourApi["start"]>(
    (tourId, options) => {
      const tour = tours.get(tourId);
      if (!tour) return false;
      const fresh = startRun(tour, role, options?.at);
      if (!fresh) return false;
      if (!run && document.activeElement instanceof HTMLElement) {
        returnFocus.current = document.activeElement;
      }
      routed.current = null;
      setChecked(null);
      setAnchor(null);
      preparing.current?.abort();
      preparing.current = null;
      if (!fresh.steps.some((step) => step.prepare)) {
        setRun(fresh);
        return true;
      }
      // Each step's look at the workspace, all at once and before anything
      // shows, so the count the reader sees is the count they will walk. A
      // prepare that fails leaves its step out rather than showing it broken.
      const controller = new AbortController();
      preparing.current = controller;
      void Promise.all(
        fresh.steps.map((step) =>
          step.prepare
            ? step.prepare(contextRef.current, controller.signal).catch(() => null)
            : Promise.resolve(undefined),
        ),
      ).then((results) => {
        if (controller.signal.aborted) return;
        preparing.current = null;
        const steps = fresh.steps.flatMap((step, index) => {
          const prepared = results[index];
          if (prepared === undefined) return [step];
          const decided = applyPrepared(step, prepared);
          return decided ? [decided] : [];
        });
        const ready = withSteps(fresh, steps, options?.at);
        if (ready) setRun(ready);
      });
      return true;
    },
    [role, run, tours],
  );

  const exit = useCallback(() => {
    if (!run) return;
    report(run, "exited");
    close();
  }, [close, report, run]);

  // A step with `skipIf` is checked on arrival, and passed over when it holds.
  useEffect(() => {
    if (!run || !step?.skipIf || !stepKey) return;
    let cancelled = false;
    void Promise.resolve()
      .then(() => step.skipIf?.(contextRef.current))
      .catch(() => false)
      .then((skip) => {
        if (cancelled) return;
        if (skip) apply(skipCurrent(run));
        else setChecked(stepKey);
      });
    return () => {
      cancelled = true;
    };
    // The run object changes when a step is marked done; only a new step is
    // an arrival.
  }, [stepKey]);

  // Each step shown is a change of progress.
  useEffect(() => {
    if (!run || !shown) return;
    report(run, run.input === "start" ? "started" : "moved");
    // Once per step shown, not per completion mark.
  }, [stepKey, shown]);

  // Finding the anchor, after navigating to the step's route if it has one.
  // A layout effect, so an anchor already on the page is found before the
  // frame paints and the coachmark never flashes its waiting state.
  useLayoutEffect(() => {
    if (!run || !step || !stepKey || !shown) return;
    if (routed.current?.key !== stepKey) {
      const target = step.route?.(contextRef.current) ?? null;
      const needed = target !== null && !routeReached(pathname, target) ? target : null;
      routed.current = { key: stepKey, awaiting: needed };
      if (needed !== null) router.push(needed);
    }
    const awaiting = routed.current.awaiting;
    if (awaiting !== null) {
      if (!routeReached(pathname, awaiting)) {
        setAnchor({ key: stepKey, state: { kind: "navigating" } });
        return;
      }
      routed.current = { key: stepKey, awaiting: null };
    }
    if (!step.anchor) {
      setAnchor({ key: stepKey, state: { kind: "none" } });
      return;
    }
    // Still on the page where it was found: nothing to look for.
    if (
      anchor?.key === stepKey &&
      anchor.state.kind === "found" &&
      anchor.state.element.isConnected &&
      isRendered(anchor.state.element)
    ) {
      return;
    }
    const present = findAnchor(step.anchor);
    if (present) {
      setAnchor({ key: stepKey, state: { kind: "found", element: present } });
      present.scrollIntoView({
        block: "center",
        inline: "nearest",
        behavior: run.input === "keyboard" ? "instant" : "auto",
      });
      return;
    }
    setAnchor({ key: stepKey, state: { kind: "pending" } });
    const controller = new AbortController();
    void waitForAnchor(step.anchor, { timeoutMs: anchorTimeoutMs, signal: controller.signal }).then(
      (element) => {
        if (controller.signal.aborted) return;
        if (element) {
          setAnchor({ key: stepKey, state: { kind: "found", element } });
          element.scrollIntoView({ block: "center", inline: "nearest" });
        } else {
          setAnchor({ key: stepKey, state: { kind: "missing" } });
        }
      },
    );
    return () => {
      controller.abort();
    };
    // `anchor` is read to skip a needless search, not to trigger one.
  }, [stepKey, shown, pathname, relocate, anchorTimeoutMs]);

  // Completion: the anchor (or one of the named ones) clicked.
  const clickIds = step ? clickTargets(step).join(" ") : "";
  useEffect(() => {
    if (!clickIds || !step) return;
    const stepId = step.id;
    const ids = new Set(clickIds.split(" "));
    const onClick = (event: MouseEvent) => {
      // The nearest anchor the click is inside, and every anchor around it:
      // a button that carries its own id inside a card that carries another.
      let node = event.target instanceof Element ? event.target : null;
      while (node) {
        const id = anchorOf(node);
        if (id === null) return;
        if (ids.has(id)) {
          complete(stepId);
          return;
        }
        node = node.closest("[data-tour]")?.parentElement ?? null;
      }
    };
    // Capture, so a control that stops propagation still counts.
    document.addEventListener("click", onClick, true);
    return () => {
      document.removeEventListener("click", onClick, true);
    };
  }, [clickIds, step, complete]);

  // Completion: a route reached.
  useEffect(() => {
    if (step?.completion?.kind !== "route") return;
    const { path, below } = step.completion;
    if (routeReached(pathname, path(contextRef.current), below)) complete(step.id);
  }, [pathname, step, complete]);

  // Completion: server state, polled and re-checked on its own event.
  const waiting = run ? isWaiting(run) : false;
  useEffect(() => {
    if (!waiting || step?.completion?.kind !== "server") return;
    const { check, intervalMs = 2000, subscribe } = step.completion;
    const stepId = step.id;
    const controller = new AbortController();
    let inFlight = false;
    const probe = () => {
      if (inFlight || controller.signal.aborted) return;
      inFlight = true;
      void check(contextRef.current, controller.signal)
        .catch(() => false)
        .then((ok) => {
          inFlight = false;
          if (!ok || controller.signal.aborted) return;
          stop();
          complete(stepId);
        });
    };
    const timer = setInterval(probe, intervalMs);
    let unsubscribe = subscribe?.(contextRef.current, probe);
    // Torn down the moment the condition holds, before the step is marked
    // done, not later in this effect's cleanup: that cleanup runs only when
    // React next flushes passive effects, so between the two a done step was
    // still polling and still subscribed (#1789).
    function stop() {
      controller.abort();
      clearInterval(timer);
      unsubscribe?.();
      unsubscribe = undefined;
    }
    probe();
    return stop;
  }, [waiting, step, complete]);

  // A tour can be opened by link: `?tour=<id>` (and `&tour_step=<id>` to
  // resume). Only a registered tour starts; the parameters are then dropped so
  // a reload does not start it again.
  useEffect(() => {
    const params = new URLSearchParams(window.location.search);
    const tourId = params.get("tour");
    if (!tourId) return;
    const at = params.get("tour_step");
    params.delete("tour");
    params.delete("tour_step");
    const query = params.toString();
    window.history.replaceState(
      null,
      "",
      `${window.location.pathname}${query ? `?${query}` : ""}${window.location.hash}`,
    );
    start(tourId, { at });
    // Once, on arrival.
  }, []);

  const api = useMemo<TourApi>(
    () => ({
      tours,
      active: run ? { tourId: run.tour.id, stepId: currentStep(run).id } : null,
      start,
      exit,
    }),
    [exit, run, start, tours],
  );

  const anchorState: AnchorState =
    anchor && anchor.key === stepKey ? anchor.state : { kind: "pending" };

  return (
    <TourApiContext.Provider value={api}>
      {children}
      {run && shown && (
        <TourOverlay
          run={run}
          anchor={anchorState}
          onNext={(input: TourInput, force?: boolean) => {
            apply(next(run, input, force));
          }}
          onBack={(input: TourInput) => {
            setRun(back(run, input));
          }}
          onJump={(to: string, input: TourInput) => {
            setRun(jumpTo(run, to, input));
          }}
          onExit={exit}
          onAnchorLost={() => {
            setRelocate((count) => count + 1);
          }}
        />
      )}
      {/* Always mounted while tours are on: a live region has to exist
          before its text changes for the change to be announced. */}
      <div aria-live="polite" className="sr-only" data-testid="tour-announcer">
        {run && shown ? announcement(run) : ""}
      </div>
    </TourApiContext.Provider>
  );
}
