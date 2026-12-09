/**
 * The film at the top of the page, as the page is scrolled: the app's window grows to
 * fill the screen, then holds there while the person's scrolling steps through what
 * it is doing (a stretch chosen on the timeline, handed to the assistant, answered).
 * The drawings over the film are placed in its own pixels (1440 × 900, the window it
 * was filmed at), read off its frames. Kept free of the DOM so it can be tested.
 */

/** Seconds into the recording at the film's first frame, read off its playback bar. */
export const FILM_STARTS_AT_S = 1.09;
/** The recording's length, as its playback bar gives it. */
export const RECORDING_S = 15.942;

/**
 * The stretch the film chooses, in seconds into the recording: the car braking from
 * 8.5 m/s to a stop (`public/argo/drive.json`'s `tf`).
 */
export const RANGE = { from: 5.8, to: 11.6 } as const;

/**
 * The keyframe the film was encoded with at the range's start (`scripts/capture/
 * hero.mjs`, `LOOP_FROM_S`), so looping back decodes a frame, not eight seconds.
 */
export const LOOP_KEYFRAME_S = 4.7;

/** The timeline's tracks in the film: where second 0 falls, and the seconds' width. */
export const TRACKS = {
  x0: 519,
  pxPerS: 56.16,
  /** The ruler, above the tracks. */
  rulerTop: 611,
  rulerBottom: 639,
  /** The foot of the last track shown, at the playback bar. */
  bottom: 850,
} as const;

/** Where second `t` of the recording falls across the tracks, in the film's pixels. */
export function trackX(t: number): number {
  return TRACKS.x0 + TRACKS.pxPerS * t;
}

/** The recording's second at the film's second `filmS`. */
export function recordingAt(filmS: number): number {
  return filmS + FILM_STARTS_AT_S;
}

/** The film's second at the recording's second `t`. */
export function filmAt(t: number): number {
  return t - FILM_STARTS_AT_S;
}

/**
 * Where the film must jump to so playback stays inside `range`, as Loop holds it in
 * the app, or null while it is already there.
 */
export function heldTo(
  filmS: number,
  range: { from: number; to: number } = RANGE,
): number | null {
  const t = recordingAt(filmS);
  // A seek lands on the frame at or a little before the time asked for.
  if (t < range.from - 0.1 || t >= range.to) return filmAt(range.from);
  return null;
}

/** What the page measures to place the film. */
export interface FilmLayout {
  /** Where the film's tall track starts, down the document. */
  trackTop: number;
  /** The screen. */
  viewport: { width: number; height: number };
  /** The window at its size in the page, before it grows. */
  frame: { width: number; height: number };
  /** How far the page scrolls, once the film is pinned, while the window grows. */
  growPx: number;
  /** How far the page scrolls for each step. */
  stepPx: number;
  /** How many steps there are. */
  steps: number;
}

/** The film at one place on the page. */
export interface FilmState {
  /** How far the window has grown, 0 at its place in the page to 1 filling the screen. */
  grown: number;
  /** The step showing. */
  step: number;
  /**
   * Whether the window lies under the page's own header, which then steps aside so
   * the app's logo and buttons are not written over.
   */
  immersed: boolean;
}

const clamp = (value: number, low = 0, high = 1) =>
  Math.min(high, Math.max(low, value));

/** How tall the film's track is: the screen it is pinned in, and the scrolling it takes. */
export function trackHeight(layout: FilmLayout): number {
  return layout.viewport.height + layout.growPx + layout.steps * layout.stepPx;
}

/**
 * The film at `scrollY`: it grows from the first pixel scrolled until it has been
 * pinned for `growPx`, then each step takes `stepPx` of scrolling.
 */
export function filmState(scrollY: number, layout: FilmLayout): FilmState {
  const grownBy = layout.trackTop + layout.growPx;
  const grown = grownBy <= 0 ? 1 : clamp(scrollY / grownBy);
  const into = scrollY - grownBy;
  const step =
    into < 0 ? 0 : Math.min(layout.steps - 1, Math.floor(into / layout.stepPx));
  // The pinned screen's top, which follows the page until it pins and after it lets go.
  const pinnedAt =
    layout.trackTop + layout.growPx + layout.steps * layout.stepPx;
  const stageTop =
    scrollY < layout.trackTop
      ? layout.trackTop - scrollY
      : Math.min(0, pinnedAt - scrollY);
  const { y, scale } = frameTransform(grown, layout);
  const top = stageTop + y;
  const bottom = top + layout.frame.height * scale;
  return { grown, step, immersed: top < HEADER_PX && bottom > 0 };
}

/** How tall the page's own header is, from the screen's top. */
export const HEADER_PX = 64;

/**
 * How dark the whole screen is behind the window: none while it sits in the page,
 * darkening as it grows until the screen is the app's frame, and clearing again as
 * the film scrolls away, over `clearPx`. The dark covers the whole screen, so it never
 * has an edge of its own to cross the page.
 */
export function backdropAt(
  scrollY: number,
  layout: FilmLayout,
  clearPx = 0.6 * layout.viewport.height,
): number {
  const { grown } = filmState(scrollY, layout);
  const letGo = layout.trackTop + layout.growPx + layout.steps * layout.stepPx;
  const gone =
    clearPx <= 0 ? (scrollY >= letGo ? 1 : 0) : (scrollY - letGo) / clearPx;
  return smooth((grown - 0.15) / 0.85) * (1 - smooth(gone));
}

/** Eased both ways, so the window sets off and arrives gently under the scroll. */
export function smooth(t: number): number {
  const x = clamp(t);
  return x * x * (3 - 2 * x);
}

/**
 * How the window is moved and scaled from the top centre of its place, `grown` of the
 * way to filling the screen: as large as fits whole, in the middle.
 */
export function frameTransform(
  grown: number,
  layout: Pick<FilmLayout, "viewport" | "frame">,
): { y: number; scale: number } {
  const { viewport, frame } = layout;
  if (frame.width <= 0 || frame.height <= 0) return { y: 0, scale: 1 };
  const full = Math.min(
    viewport.width / frame.width,
    viewport.height / frame.height,
  );
  const y = (viewport.height - frame.height * full) / 2;
  const t = smooth(grown);
  return { y: y * t, scale: 1 + (full - 1) * t };
}

/**
 * Which part of a scene that plays once is showing `elapsed` ms after it began: each
 * part held for its time, then `durations.length` once it has all played.
 */
export function onceStepAt(
  elapsed: number,
  durations: readonly number[],
): number {
  let end = 0;
  for (let i = 0; i < durations.length; i++) {
    end += Math.max(0, durations[i] ?? 0);
    if (elapsed < end) return i;
  }
  return durations.length;
}

/**
 * How much of the logo is in colour while the page loads: a slow walk to most of it
 * while waiting, so it keeps moving however long the page takes; all of it once done.
 */
export function loaderFill(waitedMs: number, done: boolean): number {
  if (done) return 1;
  // Towards 0.7, never reaching it: half the way in the first 1.2 s.
  return 0.7 * (1 - 2 ** (-waitedMs / 1200));
}
