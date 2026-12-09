/**
 * The film of the app at the top of the page, made off the real app's window by
 * `scripts/capture/hero.mjs` into `public/app/`. The cards below it are drawn
 * (`components/cards/`), so they fit their cards at every width.
 */

/** The hero: the app playing the Argoverse drive once round, and its first frame. */
export const HERO = {
  video: "/app/hero.mp4",
  /** For narrow screens, where the large one would only cost more to fetch. */
  small: "/app/hero-sm.mp4",
  poster: "/app/hero.webp",
  /** The window it was filmed at, in CSS pixels. */
  width: 1440,
  height: 900,
} as const;

/** The widest screen, in CSS pixels, given the small video. */
export const SMALL_UNTIL = 720;

/** Which video a screen `width` CSS pixels wide is given. */
export function heroVideo(width: number): string {
  return width <= SMALL_UNTIL ? HERO.small : HERO.video;
}
