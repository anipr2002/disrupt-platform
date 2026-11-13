/**
 * Finds signals by name as the user types.
 *
 * The matching is done by uFuzzy, which is small and fast enough to search tens of
 * thousands of names on every key press.
 */

import uFuzzy from "@leeoniya/ufuzzy";

const fuzzy = new uFuzzy({
  // Letters of one word may have others between them, so "j0vel" finds
  // "joint0/velocity". Signal names are long paths and nobody types them in full.
  intraIns: 12,
  // What may sit between those letters. The separators matter: without "/" a typed
  // word could never continue past the end of one part of a signal's path.
  intraChars: "[a-z\\d'/_.:-]",
});

/**
 * The positions in `names` of the signals matching `query`, best match first. With
 * nothing typed, every signal, in the order given.
 */
export function searchSignals(
  names: readonly string[],
  query: string,
): number[] {
  if (query.trim() === "") return names.map((_, index) => index);

  // The 1 lets the words of the query appear in any order.
  const [matches, info, order] = fuzzy.search(names as string[], query, 1);
  if (!matches) return [];
  return info && order ? order.map((rank) => info.idx[rank]) : matches;
}
