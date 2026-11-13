/**
 * Turns the engine's two forms of data into strokes for the renderer to draw.
 *
 * A stroke is a straight line from `(x0, value0)` to `(x1, value1)`, where `x` is a
 * fraction of the plot's width. This file holds the geometry and nothing else: no
 * canvas and no WebGL, so every rule about what gets joined to what can be tested on
 * its own.
 */

/** Samples get markers once they are, on average, at least this many CSS pixels apart. */
const MARKER_MIN_SPACING = 8;

/**
 * How far outside the plot, as a fraction of its width, a stroke may start or end.
 * The engine's neighbouring samples can lie arbitrarily far away; strokes are cut back
 * to this range so the shader never works with enormous coordinates.
 */
const REACH_BEFORE = -0.5;
const REACH_AFTER = 1.5;

/** A growable list of strokes, stored as `(x0, value0, x1, value1)` each. */
export class Strokes {
  data = new Float32Array(0);
  /** Number of floats in use: four per stroke. */
  length = 0;

  /** Empties the list and makes room for `maxStrokes`. */
  reset(maxStrokes: number): void {
    if (this.data.length < maxStrokes * 4) {
      this.data = new Float32Array(maxStrokes * 4);
    }
    this.length = 0;
  }

  /** Adds a stroke and returns where it was written, so it can be adjusted later. */
  add(x0: number, v0: number, x1: number, v1: number): number {
    const at = this.length;
    this.data[at] = x0;
    this.data[at + 1] = v0;
    this.data[at + 2] = x1;
    this.data[at + 3] = v1;
    this.length = at + 4;
    return at;
  }
}

/** The smallest and largest finite value in view. */
export class Extent {
  lo = Number.POSITIVE_INFINITY;
  hi = Number.NEGATIVE_INFINITY;

  reset(): void {
    this.lo = Number.POSITIVE_INFINITY;
    this.hi = Number.NEGATIVE_INFINITY;
  }

  /** Widens the extent to include `value`, ignoring infinities and `NaN`. */
  see(value: number): void {
    if (value < this.lo && value !== Number.NEGATIVE_INFINITY) this.lo = value;
    if (value > this.hi && value !== Number.POSITIVE_INFINITY) this.hi = value;
  }

  /** True when nothing finite has been seen. */
  get empty(): boolean {
    return !(this.lo <= this.hi);
  }
}

/**
 * Turns min/max pairs into one vertical stroke per bucket.
 *
 * Two neighbouring buckets whose ranges do not overlap would leave a hole where the
 * signal moved from one to the other, so each is stretched to meet the other halfway.
 * Buckets separated by empty ones are joined by a stroke between their nearest ends,
 * unless the engine marked an interruption between them.
 */
export function bucketStrokes(
  pairs: Float32Array,
  lines: Strokes,
  extent: Extent,
): void {
  const count = pairs.length / 2;
  // At most one stroke per bucket plus one joining it to the bucket before.
  lines.reset(count * 2);

  let previous = -1; // where the previous bucket's stroke was written
  let previousBucket = 0;
  let previousX = 0;
  let previousMin = 0;
  let previousMax = 0;
  let interrupted = false;

  for (let bucket = 0; bucket < count; bucket++) {
    const min = pairs[bucket * 2];
    const max = pairs[bucket * 2 + 1];
    if (Number.isNaN(min)) continue;
    if (min > max) {
      interrupted = true;
      continue;
    }

    const x = (bucket + 0.5) / count;
    let low = min;
    let high = max;
    if (previous >= 0 && !interrupted) {
      if (bucket - previousBucket === 1) {
        if (previousMax < min) {
          low = (previousMax + min) / 2;
          lines.data[previous + 3] = Math.max(lines.data[previous + 3], low);
        } else if (previousMin > max) {
          high = (previousMin + max) / 2;
          lines.data[previous + 1] = Math.min(lines.data[previous + 1], high);
        }
      } else if (previousMax < min) {
        lines.add(previousX, previousMax, x, min);
      } else if (previousMin > max) {
        lines.add(previousX, previousMin, x, max);
      } else {
        const shared =
          (Math.max(previousMin, min) + Math.min(previousMax, max)) / 2;
        lines.add(previousX, shared, x, shared);
      }
    }
    interrupted = false;

    previous = lines.add(x, low, x, high);
    previousBucket = bucket;
    previousX = x;
    previousMin = min;
    previousMax = max;
    extent.see(min);
    extent.see(max);
  }
}

/**
 * Turns individual samples into strokes joining each to the next, with a marker on
 * each once they are far enough apart to tell apart. `plotWidth` is in CSS pixels.
 */
export function pointStrokes(
  pairs: Float32Array,
  plotWidth: number,
  lines: Strokes,
  markers: Strokes,
  extent: Extent,
): void {
  const count = pairs.length / 2;
  lines.reset(count);
  markers.reset(count);

  let inView = 0;
  for (let i = 0; i < count; i++) {
    const x = pairs[i * 2];
    if (x >= 0 && x <= 1 && Number.isFinite(pairs[i * 2 + 1])) inView++;
  }
  const showMarkers = inView > 0 && plotWidth / inView >= MARKER_MIN_SPACING;

  let hasPrevious = false;
  let previousJoined = false;
  let previousX = 0;
  let previousValue = 0;
  // A sample with nothing to join it to on either side still has to be visible.
  const dot = (x: number, value: number) => {
    if (x < 0 || x > 1) return;
    lines.add(x, value, x, value);
    extent.see(value);
  };

  for (let i = 0; i < count; i++) {
    const x = pairs[i * 2];
    const value = pairs[i * 2 + 1];
    if (!Number.isFinite(value)) {
      if (hasPrevious && !previousJoined) dot(previousX, previousValue);
      hasPrevious = false;
      continue;
    }

    if (hasPrevious) join(previousX, previousValue, x, value, lines, extent);
    previousJoined = hasPrevious;
    if (showMarkers && x >= 0 && x <= 1) markers.add(x, value, x, value);

    hasPrevious = true;
    previousX = x;
    previousValue = value;
  }
  if (hasPrevious && !previousJoined) dot(previousX, previousValue);
}

/** Adds the stroke from one sample to the next, cut back to what can be seen. */
function join(
  x0: number,
  v0: number,
  x1: number,
  v1: number,
  lines: Strokes,
  extent: Extent,
): void {
  if (x1 < REACH_BEFORE || x0 > REACH_AFTER) return;
  const at = (x: number) =>
    x1 === x0 ? v0 : v0 + ((v1 - v0) * (x - x0)) / (x1 - x0);

  lines.add(
    Math.max(x0, REACH_BEFORE),
    x0 < REACH_BEFORE ? at(REACH_BEFORE) : v0,
    Math.min(x1, REACH_AFTER),
    x1 > REACH_AFTER ? at(REACH_AFTER) : v1,
  );
  // Only the part inside the plot decides the lane's range.
  if (x1 >= 0 && x0 <= 1) {
    extent.see(x0 < 0 ? at(0) : v0);
    extent.see(x1 > 1 ? at(1) : v1);
  }
}
