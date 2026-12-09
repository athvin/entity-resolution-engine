import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { usePricingEstimate } from "@/lib/pricing/estimate";
import reference from "@/lib/pricing/reference.json";

const useQuote = ({ records }: { records: number }) =>
  usePricingEstimate({ quote: { records, term: "yearly", support: false } });

function response(records: number) {
  return Response.json({ quote: { ...reference.homeQuote, records }, savings: null });
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe("public pricing estimates", () => {
  it("uses generated prices for the initial render and makes one request after edits settle", async () => {
    vi.useFakeTimers();
    const fetch = vi.spyOn(globalThis, "fetch").mockResolvedValue(response(50_000));
    const { result, rerender } = renderHook(useQuote, {
      initialProps: { records: reference.homeQuote.records },
    });
    expect(result.current.quote?.records).toBe(reference.homeQuote.records);
    rerender({ records: 20_000 });
    rerender({ records: 30_000 });
    rerender({ records: 50_000 });
    expect(fetch).not.toHaveBeenCalled();
    await act(async () => vi.advanceTimersByTimeAsync(200));
    expect(fetch).toHaveBeenCalledTimes(1);
    const [endpoint, request] = fetch.mock.calls[0] ?? [];
    expect(endpoint).toBe("/app-api/pricing/estimate");
    expect(request?.credentials).toBe("omit");
    expect(request?.body).toBe('{"quote":{"records":50000,"term":"yearly","support":false}}');
    expect(result.current.quote?.records).toBe(50_000);
  });

  it("keeps the latest price when an older response arrives afterward", async () => {
    vi.useFakeTimers();
    const older = Promise.withResolvers<Response>();
    const newer = Promise.withResolvers<Response>();
    const fetch = vi
      .spyOn(globalThis, "fetch")
      .mockReturnValueOnce(older.promise)
      .mockReturnValueOnce(newer.promise);
    const { result, rerender } = renderHook(useQuote, { initialProps: { records: 20_000 } });
    await act(async () => vi.advanceTimersByTimeAsync(200));
    rerender({ records: 30_000 });
    await act(async () => vi.advanceTimersByTimeAsync(200));
    expect(fetch.mock.calls[0]?.[1]?.signal?.aborted).toBe(true);
    await act(async () => {
      newer.resolve(response(30_000));
      await newer.promise;
    });
    expect(result.current.quote?.records).toBe(30_000);
    await act(async () => {
      older.resolve(response(20_000));
      await older.promise;
    });
    expect(result.current.quote?.records).toBe(30_000);
  });
});
