"use client";

import { useState } from "react";

/**
 * The moment this component mounted, for `relativeTime`.
 *
 * Read once and held, not re-read on every render: a row that said "4 minutes
 * ago" must not tick to "5 minutes ago" because something unrelated
 * re-rendered, and a list must age all of its rows against one instant. A
 * screen that needs the times to keep moving re-mounts on its own data.
 */
export function useNow(): Date {
  const [now] = useState(() => new Date());
  return now;
}
