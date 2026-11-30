/**
 * Draws the timeline: the ruler's ticks and every track on one canvas behind the
 * page's own elements (names, labels, buttons), and the thin strip of the collapsed
 * playback bar. Only draws: the rules it follows live in the files beside it, which
 * are tested.
 */

import type { LogLevel } from "@/lib/datalink/client";
import { msPerPixel, type Range, type View, xAt } from "@/lib/timeline/view";
import { SERIES_COLORS, towardsWhite } from "@/lib/workbench/palette";
import { type Clip, gapsBetween, overlaps } from "./clips";
import {
  envelope,
  filmstrip,
  latestAt,
  lowerBound,
  rateCurve,
} from "./columns";
import { seconds } from "./format";
import type { Pictures } from "./pictures";
import { type PlacedRow, rowsInView } from "./rows";
import {
  LEVELS,
  type MockEvent,
  type MockRow,
  type Recording,
  type Session,
} from "./session";

const SANS = '"Inter Variable", ui-sans-serif, system-ui, sans-serif';
const MONO = '"Geist Mono Variable", ui-monospace, monospace';

/** zinc-100: the ground a clip is drawn on, so a gap shows as white. */
const CLIP = "#f4f4f5";
/** zinc-200: the ground behind a filmstrip. */
const FILM = "#e4e4e7";
const ZINC_300 = "#d4d4d8";
const ZINC_400 = "#a1a1aa";
const ZINC_500 = "#71717a";
const ZINC_900 = "#18181b";
/** indigo-500: what is selected. */
const INDIGO = "99 102 241";

/** Room above and below what a track draws inside its row. */
const ROW_PAD = 2;
const RADIUS = 4;

export interface TrackScene {
  /** CSS pixels. */
  width: number;
  height: number;
  dpr: number;
  rulerHeight: number;
  view: View;
  rows: PlacedRow<MockRow>[];
  scrollTop: number;
  session: Session;
  events: MockEvent[];
  /** How far the compared recording is slid. */
  offsetMs: number;
  folded: ReadonlySet<string>;
  playheadMs: number;
  range: Range | null;
  levels: Record<LogLevel, string>;
  minorTicks: number[];
  majorTicks: number[];
  pictures: Pictures;
}

/** The view a row of `recording` is drawn through: the compared one is slid by its offset. */
export function viewFor(
  view: View,
  recording: "a" | "b",
  offsetMs: number,
): View {
  return recording === "b"
    ? { startMs: view.startMs - offsetMs, spanMs: view.spanMs }
    : view;
}

let hatches: { dpr: number; pattern: CanvasPattern | null } | null = null;

/** Diagonal lines, for where the app held the bridge back and messages were thinned. */
function hatch(
  ctx: CanvasRenderingContext2D,
  dpr: number,
): CanvasPattern | null {
  if (hatches?.dpr === dpr) return hatches.pattern;
  const size = Math.round(6 * dpr);
  const tile = document.createElement("canvas");
  tile.width = size;
  tile.height = size;
  const t = tile.getContext("2d");
  let pattern: CanvasPattern | null = null;
  if (t) {
    t.strokeStyle = "rgba(113,113,122,0.45)";
    t.lineWidth = dpr;
    t.beginPath();
    t.moveTo(-1, size + 1);
    t.lineTo(size + 1, -1);
    t.stroke();
    pattern = ctx.createPattern(tile, "repeat");
    // The pattern is laid in device pixels, under a transform that scales by dpr.
    pattern?.setTransform(new DOMMatrix([1 / dpr, 0, 0, 1 / dpr, 0, 0]));
  }
  hatches = { dpr, pattern };
  return pattern;
}

/** The part of a clip from `x0` to `x1` that is worth drawing: off-screen ends are cut. */
function span(x0: number, x1: number, width: number): [number, number] {
  const left = Math.max(x0, -RADIUS * 2);
  const right = Math.min(x1, width + RADIUS * 2);
  return [left, Math.max(right - left, 2)];
}

function clipShape(
  ctx: CanvasRenderingContext2D,
  x0: number,
  x1: number,
  y: number,
  h: number,
  width: number,
) {
  const [left, w] = span(x0, x1, width);
  ctx.beginPath();
  ctx.roundRect(left, y, w, h, Math.min(RADIUS, w / 2));
}

/** Words then a number, as the house writes measurements: the number in the mono face. */
function label(
  ctx: CanvasRenderingContext2D,
  words: string,
  number: string,
  x: number,
  y: number,
  colour: string,
): number {
  ctx.fillStyle = colour;
  ctx.textBaseline = "middle";
  ctx.font = `500 10px ${SANS}`;
  const wordsWidth = words ? ctx.measureText(`${words} `).width : 0;
  if (words) ctx.fillText(words, x, y);
  ctx.font = `10px ${MONO}`;
  ctx.fillText(number, x + wordsWidth, y);
  return wordsWidth + ctx.measureText(number).width;
}

/** Draws the ruler, every track in view, the range and the playhead. */
export function drawTracks(ctx: CanvasRenderingContext2D, s: TrackScene): void {
  const { width, height, dpr, rulerHeight } = s;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, width, height);

  // The ruler: small ticks between labels, and a hairline under it.
  ctx.fillStyle = ZINC_300;
  for (const x of s.minorTicks) ctx.fillRect(x, rulerHeight - 5, 1, 5);
  ctx.fillStyle = ZINC_400;
  for (const x of s.majorTicks) ctx.fillRect(x, rulerHeight - 9, 1, 9);
  ctx.fillStyle = "rgba(0,0,0,0.06)";
  ctx.fillRect(0, rulerHeight - 1, width, 1);

  ctx.save();
  ctx.beginPath();
  ctx.rect(0, rulerHeight, width, height - rulerHeight);
  ctx.clip();
  const shown = rowsInView(s.rows, s.scrollTop, height - rulerHeight);
  for (const row of shown) {
    const y = rulerHeight + row.top - s.scrollTop;
    const view = viewFor(s.view, row.spec.recording, s.offsetMs);
    drawRow(ctx, s, row, y, view);
  }
  drawStretches(ctx, s, shown);
  ctx.restore();

  // The playhead and the range run through the tracks, not the empty room below them.
  const last = s.rows[s.rows.length - 1];
  const bottom = Math.min(
    height,
    rulerHeight + (last ? last.top + last.height : 0) - s.scrollTop,
  );

  if (s.range) {
    const x0 = xAt(s.view, width, s.range.startMs);
    const x1 = xAt(s.view, width, s.range.endMs);
    ctx.fillStyle = `rgb(${INDIGO} / 0.12)`;
    ctx.fillRect(x0, 0, x1 - x0, rulerHeight - 1);
    ctx.fillStyle = `rgb(${INDIGO} / 0.05)`;
    ctx.fillRect(x0, rulerHeight, x1 - x0, bottom - rulerHeight);
    ctx.fillStyle = `rgb(${INDIGO})`;
    ctx.fillRect(Math.round(x0 * dpr) / dpr, 0, 1, bottom);
    ctx.fillRect(Math.round(x1 * dpr) / dpr - 1, 0, 1, bottom);
  }

  const x = Math.round(xAt(s.view, width, s.playheadMs) * dpr) / dpr;
  ctx.fillStyle = ZINC_900;
  ctx.fillRect(x, 0, 1, bottom);
}

function drawRow(
  ctx: CanvasRenderingContext2D,
  s: TrackScene,
  row: PlacedRow<MockRow>,
  y: number,
  view: View,
) {
  const { spec, height: h } = row;
  const recording = spec.recording === "a" ? s.session.a : s.session.b;
  switch (spec.kind) {
    case "recording":
      return drawExtent(ctx, s, recording, y, h, view);
    case "group":
      return drawFolded(ctx, s, spec, y, h, view);
    case "connection":
      return drawConnection(ctx, s, recording, y, h, view);
    case "events":
      return drawEvents(ctx, s, y, h, view);
  }
  const data = spec.data;
  if (!data) return;
  const top = y + ROW_PAD;
  const inner = h - 2 * ROW_PAD;
  const startMs = view.startMs;
  const endMs = view.startMs + view.spanMs;
  for (const clip of data.clips) {
    if (clip.endMs < startMs || clip.startMs > endMs) continue;
    const x0 = xAt(view, s.width, clip.startMs);
    const x1 = xAt(view, s.width, clip.endMs);
    switch (spec.kind) {
      case "camera":
        drawFilmstrip(ctx, s, spec, clip, x0, x1, top, inner, view);
        break;
      case "numeric":
        drawEnvelope(ctx, s, spec, clip, x0, x1, top, inner, view);
        break;
      case "density":
        drawDensity(ctx, s, spec, clip, x0, x1, top, inner, view);
        break;
      case "log":
        drawLog(ctx, s, spec, clip, x0, x1, top, inner, view);
        break;
    }
  }
  if (spec.kind !== "log")
    drawGapLengths(ctx, s, data.clips, recording, top, inner, view);
}

/** A recording's whole length, as a bar under its name, which slides with its offset. */
function drawExtent(
  ctx: CanvasRenderingContext2D,
  s: TrackScene,
  recording: Recording,
  y: number,
  h: number,
  view: View,
) {
  const x0 = xAt(view, s.width, 0);
  const x1 = xAt(view, s.width, recording.durationMs);
  clipShape(ctx, x0, x1, y + h - 10, 4, s.width);
  ctx.fillStyle = recording.id === "b" ? ZINC_400 : ZINC_300;
  ctx.fill();
}

/** A folded group: where any of its topics had data, as one thin bar. */
function drawFolded(
  ctx: CanvasRenderingContext2D,
  s: TrackScene,
  spec: MockRow,
  y: number,
  h: number,
  view: View,
) {
  if (!s.folded.has(spec.id)) return;
  ctx.fillStyle = ZINC_300;
  for (const child of s.session.rows) {
    if (child.group !== spec.id || !child.data) continue;
    for (const clip of child.data.clips) {
      const x0 = xAt(view, s.width, clip.startMs);
      const x1 = xAt(view, s.width, clip.endMs);
      if (x1 < 0 || x0 > s.width) continue;
      clipShape(ctx, x0, x1, y + h / 2 - 2, 4, s.width);
      ctx.fill();
    }
  }
}

/** The link to the bridge: a line while connected, hatching where held back, nothing while lost. */
function drawConnection(
  ctx: CanvasRenderingContext2D,
  s: TrackScene,
  recording: Recording,
  y: number,
  h: number,
  view: View,
) {
  const mid = y + h / 2;
  const lost = recording.stretches.filter((st) => st.kind === "disconnected");
  let from = 0;
  ctx.fillStyle = ZINC_300;
  for (const stretch of [
    ...lost,
    { startMs: recording.durationMs, endMs: 0 },
  ]) {
    const x0 = xAt(view, s.width, from);
    const x1 = xAt(view, s.width, stretch.startMs);
    if (x1 > 0 && x0 < s.width) ctx.fillRect(x0, mid - 0.5, x1 - x0, 1);
    from = stretch.endMs;
  }
  const sorted = [...recording.stretches].sort((a, b) => a.startMs - b.startMs);
  sorted.forEach((stretch, i) => {
    const x0 = xAt(view, s.width, stretch.startMs);
    const x1 = xAt(view, s.width, stretch.endMs);
    if (stretch.kind === "held-back") {
      ctx.fillStyle = "#ffffff";
      ctx.fillRect(x0, y + 4, x1 - x0, h - 8);
      ctx.fillStyle = hatch(ctx, s.dpr) ?? ZINC_300;
      ctx.fillRect(x0, y + 4, x1 - x0, h - 8);
    }
    // Said beside the stretch when there is room before the next one.
    const words = stretch.kind === "held-back" ? "Held back" : "No connection";
    const next = sorted[i + 1];
    const room = (next ? xAt(view, s.width, next.startMs) : s.width) - (x1 + 6);
    ctx.font = `500 10px ${SANS}`;
    const needed = ctx.measureText(`${words} 0.000 s`).width + 8;
    if (room >= needed && x1 + 6 < s.width) {
      label(
        ctx,
        words,
        seconds(stretch.endMs - stretch.startMs),
        x1 + 6,
        mid,
        ZINC_500,
      );
    }
  });
}

/** Where the app held the bridge back or had no connection, through every track of that recording. */
function drawStretches(
  ctx: CanvasRenderingContext2D,
  s: TrackScene,
  shown: PlacedRow<MockRow>[],
) {
  const tracks = shown.filter(
    (row) =>
      row.spec.recording === "a" &&
      row.spec.kind !== "recording" &&
      row.spec.kind !== "connection",
  );
  if (tracks.length === 0) return;
  const top = s.rulerHeight + tracks[0].top - s.scrollTop;
  const last = tracks[tracks.length - 1];
  const bottom = s.rulerHeight + last.top + last.height - s.scrollTop;
  for (const stretch of s.session.a.stretches) {
    const x0 = xAt(s.view, s.width, stretch.startMs);
    const x1 = xAt(s.view, s.width, stretch.endMs);
    if (x1 < 0 || x0 > s.width) continue;
    if (stretch.kind === "held-back") {
      ctx.fillStyle = hatch(ctx, s.dpr) ?? ZINC_300;
      ctx.globalAlpha = 0.55;
      ctx.fillRect(x0, top, x1 - x0, bottom - top);
      ctx.globalAlpha = 1;
    } else {
      ctx.strokeStyle = ZINC_300;
      ctx.lineWidth = 1;
      ctx.setLineDash([3, 3]);
      for (const x of [x0, x1]) {
        const crisp = Math.round(x * s.dpr) / s.dpr + 0.5 / s.dpr;
        ctx.beginPath();
        ctx.moveTo(crisp, top);
        ctx.lineTo(crisp, bottom);
        ctx.stroke();
      }
      ctx.setLineDash([]);
    }
  }
}

function drawFilmstrip(
  ctx: CanvasRenderingContext2D,
  s: TrackScene,
  spec: MockRow,
  clip: Clip,
  x0: number,
  x1: number,
  top: number,
  inner: number,
  view: View,
) {
  const data = spec.data;
  if (!data?.camera) return;
  const recording = spec.recording === "a" ? s.session.a : s.session.b;
  const frameH = inner;
  const frameW = Math.round((frameH * 4) / 3);
  const msPerFrame = frameW * msPerPixel(view, s.width);

  ctx.save();
  clipShape(ctx, x0, x1, top, inner, s.width);
  ctx.fillStyle = FILM;
  ctx.fill();
  ctx.clip();
  const starts = filmstrip(
    clip.startMs,
    clip.endMs,
    view.startMs,
    view.startMs + view.spanMs,
    msPerFrame,
  );
  const deviceW = frameW * s.dpr;
  const deviceH = frameH * s.dpr;
  for (const t of starts) {
    const index = Math.max(clip.first, latestAt(data.times, t));
    const picture = s.pictures.get(
      `${spec.id}:${index}:${deviceW}x${deviceH}`,
      data.camera,
      data.times[index] + recording.leadMs,
      deviceW,
      deviceH,
    );
    const x = xAt(view, s.width, t);
    if (picture) ctx.drawImage(picture, x, top, frameW, frameH);
    if (t > clip.startMs) {
      ctx.fillStyle = "rgba(255,255,255,0.75)";
      ctx.fillRect(x, top, 1, frameH);
    }
  }
  ctx.restore();
  // A hairline of pure black at low strength, as every picture in the app gets.
  clipShape(ctx, x0, x1, top + 0.5, inner - 1, s.width);
  ctx.strokeStyle = "rgba(0,0,0,0.1)";
  ctx.lineWidth = 1;
  ctx.stroke();
}

function drawEnvelope(
  ctx: CanvasRenderingContext2D,
  s: TrackScene,
  spec: MockRow,
  clip: Clip,
  x0: number,
  x1: number,
  top: number,
  inner: number,
  view: View,
) {
  const data = spec.data;
  if (!data?.values || data.lo === undefined || data.hi === undefined) return;
  const { lo, hi } = data;
  clipShape(ctx, x0, x1, top, inner, s.width);
  ctx.fillStyle = CLIP;
  ctx.fill();

  const pad = 3;
  const yOf = (v: number) =>
    top + pad + (1 - (v - lo) / (hi - lo)) * (inner - 2 * pad);
  const [left, w] = span(x0, x1, s.width);
  if (lo < 0 && hi > 0) {
    ctx.fillStyle = "rgba(0,0,0,0.07)";
    ctx.fillRect(left, Math.round(yOf(0) * s.dpr) / s.dpr, w, 1);
  }

  // One column per device pixel: the envelope the engine would send for this width.
  const c0 = Math.max(0, Math.floor(x0 * s.dpr));
  const c1 = Math.min(Math.ceil(s.width * s.dpr), Math.ceil(x1 * s.dpr) + 1);
  if (c1 <= c0) return;
  const msPerColumn = msPerPixel(view, s.width) / s.dpr;
  const fromMs = view.startMs + c0 * msPerColumn;
  const toMs = view.startMs + c1 * msPerColumn;
  const env = envelope(data.times, data.values, clip.first, clip.last, {
    startMs: fromMs,
    msPerColumn,
    columns: c1 - c0,
  });
  ctx.beginPath();
  const least = 0.75 / s.dpr;
  // A sparse topic is drawn on to the messages just outside the view, so its line
  // reaches the edges instead of stopping at the last message on screen.
  const before = lowerBound(data.times, fromMs, clip.first, clip.last + 1) - 1;
  const after = lowerBound(data.times, toMs, clip.first, clip.last + 1);
  const firstColumn = env.min.findIndex((v) => !Number.isNaN(v));
  if (before >= clip.first && firstColumn >= 0) {
    ctx.moveTo(
      xAt(view, s.width, data.times[before]),
      yOf(data.values[before]),
    );
    ctx.lineTo((c0 + firstColumn + 0.5) / s.dpr, yOf(env.first[firstColumn]));
  }
  let previous = -1;
  for (let c = 0; c < env.min.length; c++) {
    if (Number.isNaN(env.min[c])) continue;
    const x = (c0 + c + 0.5) / s.dpr;
    if (previous >= 0) {
      ctx.moveTo((c0 + previous + 0.5) / s.dpr, yOf(env.last[previous]));
      ctx.lineTo(x, yOf(env.first[c]));
    }
    const yHigh = yOf(env.max[c]);
    const yLow = yOf(env.min[c]);
    ctx.moveTo(x, Math.min(yHigh, (yHigh + yLow) / 2 - least));
    ctx.lineTo(x, Math.max(yLow, (yHigh + yLow) / 2 + least));
    previous = c;
  }
  if (after <= clip.last && previous >= 0) {
    ctx.moveTo((c0 + previous + 0.5) / s.dpr, yOf(env.last[previous]));
    ctx.lineTo(xAt(view, s.width, data.times[after]), yOf(data.values[after]));
  }
  ctx.strokeStyle = SERIES_COLORS[data.slot ?? 0];
  ctx.lineWidth = 1.25;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.stroke();
  ctx.lineCap = "butt";
}

function drawDensity(
  ctx: CanvasRenderingContext2D,
  s: TrackScene,
  spec: MockRow,
  clip: Clip,
  x0: number,
  x1: number,
  top: number,
  inner: number,
  view: View,
) {
  const data = spec.data;
  if (!data?.rateHz) return;
  clipShape(ctx, x0, x1, top, inner, s.width);
  ctx.fillStyle = CLIP;
  ctx.fill();
  const c0 = Math.max(0, Math.floor(x0));
  const c1 = Math.min(Math.ceil(s.width), Math.ceil(x1) + 1);
  if (c1 <= c0) return;
  const msPerColumn = msPerPixel(view, s.width);
  // Counted over eight usual periods, or three pixels when zoomed far out.
  const windowMs = Math.max(8000 / data.rateHz, 3 * msPerColumn);
  const rates = rateCurve(
    data.times,
    clip,
    { startMs: view.startMs + c0 * msPerColumn, msPerColumn, columns: c1 - c0 },
    windowMs,
  );
  // Full height is a little over the topic's usual rate, so thinning shows as a dip.
  const full = data.rateHz * 1.15;
  const room = inner - 4;
  const bottom = top + inner - 2;
  const left = Math.max(x0, c0);
  const right = Math.min(x1, c1);
  ctx.beginPath();
  ctx.moveTo(left, bottom);
  for (let i = 0; i < rates.length; i++) {
    const x = Math.min(right, Math.max(left, c0 + i + 0.5));
    ctx.lineTo(x, bottom - Math.min(1, rates[i] / full) * room);
  }
  ctx.lineTo(right, bottom);
  ctx.closePath();
  ctx.fillStyle = ZINC_300;
  ctx.fill();
}

function drawLog(
  ctx: CanvasRenderingContext2D,
  s: TrackScene,
  spec: MockRow,
  clip: Clip,
  x0: number,
  x1: number,
  top: number,
  inner: number,
  view: View,
) {
  const data = spec.data;
  if (!data?.levels) return;
  clipShape(ctx, x0, x1, top, inner, s.width);
  ctx.fillStyle = CLIP;
  ctx.fill();
  // Quiet levels first, so a warning or an error is never drawn over.
  for (let level = 0; level < LEVELS.length; level++) {
    ctx.fillStyle = s.levels[LEVELS[level]];
    const tall =
      level >= 2 ? inner - 4 : level === 1 ? inner * 0.55 : inner * 0.4;
    const wide = level >= 2 ? 2 : 1;
    for (let i = clip.first; i <= clip.last; i++) {
      if (data.levels[i] !== level) continue;
      const x = xAt(view, s.width, data.times[i]);
      if (x < -2 || x > s.width + 2) continue;
      ctx.fillRect(
        Math.round(x * s.dpr) / s.dpr - wide / 2,
        top + (inner - tall) / 2,
        wide,
        tall,
      );
    }
  }
}

/** How long each gap lasted, written in it when it is wide enough to hold the words. */
function drawGapLengths(
  ctx: CanvasRenderingContext2D,
  s: TrackScene,
  clips: Clip[],
  recording: Recording,
  top: number,
  inner: number,
  view: View,
) {
  const lost = recording.stretches.filter((st) => st.kind === "disconnected");
  ctx.font = `10px ${MONO}`;
  for (const gap of gapsBetween(clips)) {
    // A gap the lost connection explains is said once, on the connection's row.
    if (lost.some((stretch) => overlaps(stretch, gap))) continue;
    const x0 = xAt(view, s.width, gap.startMs);
    const x1 = xAt(view, s.width, gap.endMs);
    if (x1 < 0 || x0 > s.width) continue;
    const text = seconds(gap.endMs - gap.startMs);
    const needed = ctx.measureText(text).width;
    if (x1 - x0 < needed + 16) continue;
    ctx.fillStyle = ZINC_400;
    ctx.textBaseline = "middle";
    ctx.fillText(text, (x0 + x1) / 2 - needed / 2, top + inner / 2);
  }
}

function drawEvents(
  ctx: CanvasRenderingContext2D,
  s: TrackScene,
  y: number,
  h: number,
  view: View,
) {
  const top = y + ROW_PAD;
  const inner = h - 2 * ROW_PAD;
  for (const event of s.events) {
    const x0 = xAt(view, s.width, event.startMs);
    const x1 = xAt(view, s.width, event.endMs);
    if (x1 < 0 || x0 > s.width) continue;
    const colour = SERIES_COLORS[event.slot];
    clipShape(ctx, x0, x1, top, inner, s.width);
    ctx.fillStyle = towardsWhite(colour, 0.84);
    ctx.fill();
    ctx.save();
    ctx.clip();
    ctx.fillStyle = colour;
    ctx.fillRect(Math.max(x0, -4), top, 2, inner);
    const [left, w] = span(x0, x1, s.width);
    if (w > 28) {
      ctx.font = `500 11px ${SANS}`;
      ctx.fillStyle = "#3f3f46";
      ctx.textBaseline = "middle";
      ctx.fillText(event.name, Math.max(left, 0) + 7, top + inner / 2 + 0.5);
    }
    ctx.restore();
  }
}

/** What the collapsed playback bar's strip shows, across the whole recording. */
export interface StripScene {
  width: number;
  height: number;
  dpr: number;
  session: Session;
  events: MockEvent[];
  playheadMs: number;
  range: Range | null;
  /** Up to where the file has been read. */
  bufferedMs: number;
}

/** Draws the collapsed bar's strip: where there is data, what is buffered, events, the playhead. */
export function drawStrip(ctx: CanvasRenderingContext2D, s: StripScene): void {
  const { width, height, dpr, session } = s;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, width, height);
  const view: View = { startMs: 0, spanMs: session.a.durationMs };
  const mid = Math.round(height / 2) + 2;
  const barH = 6;

  ctx.beginPath();
  ctx.roundRect(0, mid - barH / 2, width, barH, barH / 2);
  ctx.fillStyle = CLIP;
  ctx.fill();
  ctx.save();
  ctx.clip();
  // Where any topic had data: the lost connection shows as the one break.
  const covered: [number, number][] = [];
  for (const row of session.rows) {
    if (row.recording !== "a" || !row.data) continue;
    for (const clip of row.data.clips) covered.push([clip.startMs, clip.endMs]);
  }
  covered.sort((a, b) => a[0] - b[0]);
  const merged: [number, number][] = [];
  for (const [a, b] of covered) {
    const last = merged[merged.length - 1];
    if (last && a <= last[1] + 200) last[1] = Math.max(last[1], b);
    else merged.push([a, b]);
  }
  for (const [a, b] of merged) {
    const x0 = xAt(view, width, a);
    const x1 = xAt(view, width, b);
    ctx.fillStyle = "#e4e4e7";
    ctx.fillRect(x0, mid - barH / 2, x1 - x0, barH);
    const xb = Math.min(x1, xAt(view, width, s.bufferedMs));
    if (xb > x0) {
      ctx.fillStyle = ZINC_300;
      ctx.fillRect(x0, mid - barH / 2, xb - x0, barH);
    }
  }
  for (const stretch of session.a.stretches) {
    if (stretch.kind !== "held-back") continue;
    const x0 = xAt(view, width, stretch.startMs);
    const x1 = xAt(view, width, stretch.endMs);
    ctx.fillStyle = hatch(ctx, dpr) ?? ZINC_400;
    ctx.fillRect(x0, mid - barH / 2, Math.max(2, x1 - x0), barH);
  }
  ctx.restore();

  // Events as short marks above the bar, in their colours.
  for (const event of s.events) {
    const x0 = xAt(view, width, event.startMs);
    const x1 = xAt(view, width, event.endMs);
    ctx.beginPath();
    ctx.roundRect(x0, mid - barH / 2 - 6, Math.max(2, x1 - x0), 3, 1.5);
    ctx.fillStyle = SERIES_COLORS[event.slot];
    ctx.fill();
  }

  if (s.range) {
    const x0 = xAt(view, width, s.range.startMs);
    const x1 = xAt(view, width, s.range.endMs);
    ctx.fillStyle = `rgb(${INDIGO} / 0.25)`;
    ctx.fillRect(x0, mid - barH / 2 - 2, Math.max(1, x1 - x0), barH + 4);
  }

  const x = xAt(view, width, s.playheadMs);
  ctx.fillStyle = ZINC_900;
  ctx.fillRect(Math.round(x * dpr) / dpr - 0.5, mid - 9, 1, 18);
  ctx.beginPath();
  ctx.arc(x, mid, 4, 0, Math.PI * 2);
  ctx.fill();
}
