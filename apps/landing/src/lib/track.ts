/**
 * The row of cards under each heading scrolls sideways and snaps each card to the
 * middle. Which card is in the middle decides which one a click on a neighbour
 * moves past, and which one the arrow keys move from.
 *
 * The row goes round for ever: its cards are laid out `COPIES` times over, and once a
 * scroll comes to rest in a copy other than the middle one, the row jumps by whole
 * copies to the same card in the middle copy, which looks exactly the same. A slot is
 * a card's place in the row across all copies; an item is which of the cards it is.
 */

/** How many times the row lays out its cards: one each side of the middle copy. */
export const COPIES = 3;

/** The card whose centre is nearest `middle`, or -1 when there are none. */
export function nearestCard(
  centres: readonly number[],
  middle: number,
): number {
  let best = -1;
  let distance = Number.POSITIVE_INFINITY;
  centres.forEach((centre, i) => {
    const d = Math.abs(centre - middle);
    if (d < distance) {
      best = i;
      distance = d;
    }
  });
  return best;
}

/** The card `step` along from `current`, held to the row's ends (`count` slots). */
export function cardAlong(
  current: number,
  step: number,
  count: number,
): number {
  if (count <= 0) return -1;
  return Math.min(count - 1, Math.max(0, current + step));
}

/** Which of `count` cards the slot shows. */
export function itemOf(slot: number, count: number): number {
  if (count <= 0) return -1;
  return ((slot % count) + count) % count;
}

/** The slot of the same card in the middle copy, where a row at rest is put back. */
export function recentred(slot: number, count: number): number {
  if (count <= 0) return -1;
  return count * Math.floor(COPIES / 2) + itemOf(slot, count);
}
