/**
 * Colouring a cloud's or grid's values as Foxglove's 3D panel does: Turbo or Rainbow
 * colour maps, or a gradient between two colours, over the smallest to the largest
 * value. Into RGBA bytes, which the GPU takes as they are. Free of three.js.
 */

/** Red, green, blue and alpha, each 0 to 255. */
export type Rgba = [number, number, number, number];

const clamp01 = (v: number) => (v < 0 ? 0 : v > 1 ? 1 : v);

/** Google's polynomial fit of Turbo, at `x` from 0 to 1. */
export function turbo(x: number): [number, number, number] {
  const t = clamp01(x);
  const r =
    0.13572138 +
    t *
      (4.6153926 +
        t *
          (-42.66032258 +
            t * (132.13108234 + t * (-152.94239396 + t * 59.28637943))));
  const g =
    0.09140261 +
    t *
      (2.19418839 +
        t *
          (4.84296658 +
            t * (-14.18503333 + t * (4.27729857 + t * 2.82956604))));
  const b =
    0.1066733 +
    t *
      (12.64194608 +
        t *
          (-60.58204836 +
            t * (110.36276771 + t * (-89.90310912 + t * 27.34824973))));
  return [clamp01(r), clamp01(g), clamp01(b)];
}

/** RViz's rainbow, as Foxglove's: blue at 0 through green to red at 1. */
export function rainbow(x: number): [number, number, number] {
  const h = (1 - clamp01(x)) * 5 + 1;
  const i = Math.floor(h);
  let f = h - i;
  if (!(i & 1)) f = 1 - f;
  const n = 1 - f;
  if (i <= 1) return [n, 0, 1];
  if (i === 2) return [0, n, 1];
  if (i === 3) return [0, 1, n];
  if (i === 4) return [n, 1, 0];
  return [1, n, 0];
}

/** `#rrggbb` or `#rrggbbaa` as bytes; `fallback` when it is neither. */
export function parseHex(hex: unknown, fallback: Rgba): Rgba {
  if (typeof hex !== "string") return fallback;
  const m = /^#([0-9a-f]{6})([0-9a-f]{2})?$/i.exec(hex.trim());
  if (!m) return fallback;
  const v = Number.parseInt(m[1], 16);
  const a = m[2] ? Number.parseInt(m[2], 16) : 255;
  return [(v >> 16) & 255, (v >> 8) & 255, v & 255, a];
}

/** How values are coloured. */
export type ValueColours =
  | { kind: "map"; map: "turbo" | "rainbow" }
  | { kind: "gradient"; from: Rgba; to: Rgba };

/** 256 colours along the map or gradient, so a million points take one lookup each. */
export function table(colours: ValueColours): Uint8Array {
  const out = new Uint8Array(256 * 4);
  for (let i = 0; i < 256; i++) {
    const x = i / 255;
    if (colours.kind === "map") {
      const [r, g, b] = colours.map === "rainbow" ? rainbow(x) : turbo(x);
      out.set([r * 255, g * 255, b * 255, 255], i * 4);
    } else {
      const { from, to } = colours;
      out.set(
        [0, 1, 2, 3].map((c) => from[c] + (to[c] - from[c]) * x),
        i * 4,
      );
    }
  }
  return out;
}

/**
 * Each value's colour as four bytes, from `min` (the table's first) to `max` (its
 * last). A value that is not finite is transparent.
 */
export function colourValues(
  values: Float32Array,
  min: number,
  max: number,
  lut: Uint8Array,
  out: Uint8Array = new Uint8Array(values.length * 4),
): Uint8Array {
  const span = max - min;
  const scale = Number.isFinite(span) && span > 0 ? 255 / span : 0;
  for (let i = 0; i < values.length; i++) {
    const v = values[i];
    const o = i * 4;
    if (!Number.isFinite(v)) {
      out[o + 3] = 0;
      continue;
    }
    let k = Math.round((v - min) * scale);
    if (k < 0) k = 0;
    else if (k > 255) k = 255;
    const l = k * 4;
    out[o] = lut[l];
    out[o + 1] = lut[l + 1];
    out[o + 2] = lut[l + 2];
    out[o + 3] = lut[l + 3];
  }
  return out;
}
