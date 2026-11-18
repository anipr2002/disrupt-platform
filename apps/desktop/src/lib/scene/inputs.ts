/**
 * The joint positions that place a scene, read from the engine: which of its signals
 * they are, and what each was at the moment shown.
 */

import type { Reading, SignalInfo } from "@/lib/datalink/client";
import {
  type FrameSystem,
  type InputValue,
  inputSignals,
} from "./frame-system";

/** The engine's id for each signal that moves a part of `system`, among `signals`. */
export function inputIds(
  system: FrameSystem,
  signals: readonly SignalInfo[],
): Map<string, number> {
  const byName = new Map(signals.map((signal) => [signal.name, signal.id]));
  const ids = new Map<string, number>();
  for (const name of inputSignals(system)) {
    const id = byName.get(name);
    if (id !== undefined) ids.set(name, id);
  }
  return ids;
}

/**
 * What each input was at the end of `readings`: the newest sample at or before the
 * moment asked about. A signal with no sample by then, or a gap, has none.
 */
export function inputsAt(
  readings: readonly Reading[],
  ids: ReadonlyMap<string, number>,
): InputValue {
  const byId = new Map(readings.map((reading) => [reading.signalId, reading]));
  return (name) => {
    const id = ids.get(name);
    if (id === undefined) return null;
    const value = byId.get(id)?.atEnd?.value;
    return value === undefined || value === null || Number.isNaN(value)
      ? null
      : value;
  };
}
