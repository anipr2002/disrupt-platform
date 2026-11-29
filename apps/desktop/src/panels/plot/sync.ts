/**
 * What Plot panels share on a page: where in time the plots with "Move with other
 * plots" look, as Foxglove's synced plots do, and the moment under the pointer, which
 * every plot marks with its crosshair.
 */

import type { View } from "@/components/trace-panel/view";
import { DEFAULT_WINDOW_NS } from "./config";

export const shared: {
  /** The view of every synced plot. */
  view: View;
  /** The moment under the pointer in any plot, nanoseconds since 1970. */
  pointerNs: bigint | null;
  /** The plot the pointer is over. */
  pointerIn: string | null;
} = {
  view: { spanNs: DEFAULT_WINDOW_NS, endNs: null },
  pointerNs: null,
  pointerIn: null,
};
