/**
 * What the machine's sampler does, in words, for the machine popover. Kept free of
 * React so the rules can be tested.
 */

import type { MachineSampling } from "@/lib/datalink/client";

/** `motor1, enc1 and sensor1`. */
function listed(names: readonly string[]): string {
  if (names.length <= 1) return names.join("");
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/**
 * `Read on the machine 1,000 times a second, and timed there: motor1 and enc1.`, or
 * null with no sampler.
 */
export function samplingWords(sampling: MachineSampling | null): string | null {
  if (!sampling) return null;
  const rate = sampling.rateHz.toLocaleString("en-US");
  return `Read on the machine ${rate} times a second, and timed there: ${listed(sampling.components)}.`;
}

/** `12 samples lost: this app fell behind.`, or null when none were. */
export function droppedWords(sampling: MachineSampling | null): string | null {
  if (!sampling || sampling.dropped === 0) return null;
  const count = sampling.dropped.toLocaleString("en-US");
  const samples = sampling.dropped === 1 ? "sample" : "samples";
  return `${count} ${samples} lost: this app fell behind.`;
}
