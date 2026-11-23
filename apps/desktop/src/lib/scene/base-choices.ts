/**
 * What the person chose places each base in the Scene, remembered per machine in the
 * window's local storage, as the machines list is, and told to the engine each time
 * that machine is connected to, since the engine forgets on every connection.
 *
 * Only a choice is remembered. A base left to the app's own choice has no entry, so
 * the app's rules (`disrupt_machine`'s `rover`) decide it afresh each time.
 */

import type { BaseChoice, BasePlacing } from "@/lib/datalink/client";

export const BASE_CHOICES_KEY = "disrupt.base-choices";

/** By machine address, then by base: the source chosen, or null for nothing. */
export type BaseChoices = Record<string, Record<string, string | null>>;

/** What was kept, or nothing for what cannot be read. */
export function parseChoices(text: string | null): BaseChoices {
  if (!text) return {};
  try {
    const parsed: unknown = JSON.parse(text);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed))
      return {};
    const out: BaseChoices = {};
    for (const [address, bases] of Object.entries(parsed)) {
      if (!bases || typeof bases !== "object" || Array.isArray(bases)) continue;
      const kept: Record<string, string | null> = {};
      for (const [base, source] of Object.entries(bases)) {
        if (source === null || typeof source === "string") kept[base] = source;
      }
      out[address] = kept;
    }
    return out;
  } catch {
    return {};
  }
}

/** `choices` with `choice` made for `base` of the machine at `address`. */
export function withChoice(
  choices: BaseChoices,
  address: string,
  base: string,
  choice: BaseChoice,
): BaseChoices {
  const bases = { ...(choices[address] ?? {}) };
  if (choice === "automatic") delete bases[base];
  else bases[base] = choice.source;
  const out = { ...choices };
  if (Object.keys(bases).length === 0) delete out[address];
  else out[address] = bases;
  return out;
}

/**
 * The choices to tell the engine for the machine at `address`, given what it says
 * places each base now: each remembered choice it does not already hold, for a base
 * it has.
 */
export function choicesToSend(
  choices: BaseChoices,
  address: string,
  placing: readonly BasePlacing[],
): Array<{ base: string; choice: BaseChoice }> {
  const kept = choices[address] ?? {};
  return placing.flatMap(({ base, source, how }) => {
    if (!(base in kept)) return [];
    const wanted = kept[base] ?? null;
    if (how === "chosen" && source === wanted) return [];
    return [{ base, choice: { source: wanted } }];
  });
}
