/**
 * Panels for a robot's cell, on a machine's dashboard: a radar's targets, a lidar's
 * scan from above, and indicators that say whether anything has fallen off. Kept as
 * the dashboard's generic panels (`{kind: "panel", type, config}`), which the engine
 * keeps as they are, under types of this app's own (`disrupt.*`), so a Foxglove layout
 * never mistakes them for its panels. Kept free of React so the rules can be read and
 * tested on their own.
 *
 * What each panel needs is found from the machine's data, not its names:
 *
 * - a radar is a sensor whose readings hold numbered targets, `t1/range_m`,
 *   `t1/bearing_deg`, `t1/present`, … (Disrupt's `disrupt:sim:radar` reads so);
 * - a lidar is a camera that gives point clouds;
 * - an indicator is a signal under a `fell/` or `alarm/` reading, where 0 is fine and
 *   anything else is not.
 */

import type { SignalInfo } from "@/lib/datalink/client";
import type { Config, GenericPanel } from "./layout";

export const RADAR = "disrupt.Radar";
export const LIDAR = "disrupt.LidarScan";
export const INDICATORS = "disrupt.Indicators";

/** One of these panels, as the picker lists it. */
export interface CellPanel {
  type: string;
  title: string;
  words: string;
}

export const CELL_PANELS: readonly CellPanel[] = [
  {
    type: RADAR,
    title: "Radar",
    words: "What a radar sees around it, at the dashboard's moment",
  },
  {
    type: LIDAR,
    title: "Lidar scan",
    words: "A lidar's points from above, as they arrive",
  },
  {
    type: INDICATORS,
    title: "Indicators",
    words: "Whether each thing is in place, at the dashboard's moment",
  },
];

/** What the machine open offers these panels. */
export interface CellOffer {
  /** Sensors that read like a radar. */
  radars: readonly string[];
  /** Cameras that give point clouds. */
  clouds: readonly string[];
  /** Signals that read as indicators. */
  indicators: readonly string[];
}

/** Whether a panel of `type` can be added now, and why not when it cannot. */
export function canAddCell(
  type: string,
  offer: CellOffer,
  anySignals: boolean,
): { ok: true } | { ok: false; why: string } {
  switch (type) {
    case RADAR:
      return offer.radars.length > 0
        ? { ok: true }
        : { ok: false, why: "No sensor here reads like a radar" };
    case LIDAR:
      return offer.clouds.length > 0
        ? { ok: true }
        : { ok: false, why: "No camera here gives point clouds" };
    default:
      return anySignals
        ? { ok: true }
        : { ok: false, why: "No signals have been read yet" };
  }
}

/** This app's title for a cell panel's type, or null for any other type. */
export function cellTitle(type: string): string | null {
  return CELL_PANELS.find((p) => p.type === type)?.title ?? null;
}

/** Whether `panel` is one of the cell panels. */
export function isCellPanel(panel: {
  kind: string;
  type?: string;
}): panel is GenericPanel {
  return panel.kind === "panel" && cellTitle(panel.type ?? "") !== null;
}

// ── Radar ─────────────────────────────────────────────────────────────────────────

/** The most targets a radar panel reads. */
export const MOST_TARGETS = 8;

/** The sensors that read like a radar, in the order their signals came. */
export function radarsOf(signals: readonly SignalInfo[]): string[] {
  const found: string[] = [];
  for (const s of signals) {
    const match = /^(.+)\/t1\/range_m$/.exec(s.name);
    if (match && !found.includes(match[1])) found.push(match[1]);
  }
  return found;
}

/** The signal ids a radar panel asks for: the field, then each target's four numbers. */
export interface RadarIds {
  fov: number | null;
  maxRange: number | null;
  targets: {
    slot: number;
    present: number | null;
    range: number;
    bearing: number;
    speed: number | null;
  }[];
}

export function radarIds(
  sensor: string,
  idOf: (name: string) => number | undefined,
): RadarIds {
  const targets: RadarIds["targets"] = [];
  for (let slot = 1; slot <= MOST_TARGETS; slot++) {
    const range = idOf(`${sensor}/t${slot}/range_m`);
    const bearing = idOf(`${sensor}/t${slot}/bearing_deg`);
    if (range === undefined || bearing === undefined) continue;
    targets.push({
      slot,
      present: idOf(`${sensor}/t${slot}/present`) ?? null,
      range,
      bearing,
      speed: idOf(`${sensor}/t${slot}/speed_mps`) ?? null,
    });
  }
  return {
    fov: idOf(`${sensor}/fov_deg`) ?? null,
    maxRange: idOf(`${sensor}/max_range_m`) ?? null,
    targets,
  };
}

/** Every id in `ids`, once, for one request. */
export function radarRequest(ids: RadarIds): number[] {
  const all = [ids.fov, ids.maxRange];
  for (const t of ids.targets) all.push(t.present, t.range, t.bearing, t.speed);
  return [...new Set(all.filter((id): id is number => id !== null))];
}

/** One target seen. */
export interface Target {
  slot: number;
  rangeM: number;
  /** Counter-clockwise from straight ahead, seen from above. */
  bearingDeg: number;
  /** Along the line of sight; negative when coming closer. Null when not read. */
  speedMps: number | null;
}

/** What a radar sees at one moment, from each signal's value there. */
export interface RadarView {
  fovDeg: number;
  maxRangeM: number;
  targets: Target[];
}

/** The field a radar is drawn with when it does not say its own. */
export const DEFAULT_FOV_DEG = 120;
export const DEFAULT_RANGE_M = 8;

export function radarView(
  ids: RadarIds,
  read: (id: number | null) => number | null,
): RadarView {
  const fov = read(ids.fov);
  const range = read(ids.maxRange);
  const targets: Target[] = [];
  for (const t of ids.targets) {
    const present = read(t.present);
    const rangeM = read(t.range);
    const bearingDeg = read(t.bearing);
    if (t.present !== null && present !== null && present <= 0) continue;
    if (rangeM === null || bearingDeg === null || rangeM <= 0) continue;
    targets.push({
      slot: t.slot,
      rangeM,
      bearingDeg,
      speedMps: read(t.speed),
    });
  }
  return {
    fovDeg: fov !== null && fov > 0 && fov <= 360 ? fov : DEFAULT_FOV_DEG,
    maxRangeM: range !== null && range > 0 ? range : DEFAULT_RANGE_M,
    targets,
  };
}

/** Where a target is drawn, in metres: x to the right, y straight ahead. */
export function targetXY(target: Target): { x: number; y: number } {
  const a = (target.bearingDeg * Math.PI) / 180;
  return { x: -target.rangeM * Math.sin(a), y: target.rangeM * Math.cos(a) };
}

/** Rings at round distances, about four of them, out to `maxM`. */
export function rangeRings(maxM: number): number[] {
  const steps = [0.5, 1, 2, 2.5, 5, 10, 20, 25, 50, 100];
  const step = steps.find((s) => maxM / s <= 4) ?? steps[steps.length - 1];
  const rings: number[] = [];
  for (let r = step; r <= maxM + 1e-9; r += step) rings.push(r);
  return rings;
}

/** The nearest target, or null when none is seen. */
export function nearest(view: RadarView): Target | null {
  let best: Target | null = null;
  for (const t of view.targets) if (!best || t.rangeM < best.rangeM) best = t;
  return best;
}

// ── Lidar ─────────────────────────────────────────────────────────────────────────

/**
 * How far a scan is drawn: past most of its points but not out to the odd far one, so
 * the cell stays large on screen. Points are x, y, z triples, in metres.
 */
export function scanReach(positions: Float32Array, fallbackM = 6): number {
  const count = Math.floor(positions.length / 3);
  if (count === 0) return fallbackM;
  const step = Math.max(1, Math.floor(count / 2000));
  const ranges: number[] = [];
  for (let i = 0; i < count; i += step) {
    const x = positions[i * 3];
    const y = positions[i * 3 + 1];
    ranges.push(Math.hypot(x, y));
  }
  ranges.sort((a, b) => a - b);
  const far = ranges[Math.floor(ranges.length * 0.95)] ?? fallbackM;
  return Math.max(1, Math.ceil(far));
}

/** The lowest and highest z of a scan, for shading its points by height. */
export function heightRange(positions: Float32Array): [number, number] {
  let low = Number.POSITIVE_INFINITY;
  let high = Number.NEGATIVE_INFINITY;
  for (let i = 2; i < positions.length; i += 3) {
    const z = positions[i];
    if (z < low) low = z;
    if (z > high) high = z;
  }
  return Number.isFinite(low) ? [low, high] : [0, 1];
}

// ── Indicators ────────────────────────────────────────────────────────────────────

/** The signals that read as indicators, in the order they came. */
export function indicatorsOf(signals: readonly SignalInfo[]): string[] {
  return signals
    .filter((s) => /(^|\/)(fell|alarm)\/[^/]+$/.test(s.name))
    .map((s) => s.name);
}

/** What one indicator says. */
export interface IndicatorLook {
  label: string;
  /** True while all is well: the value is 0. */
  fine: boolean;
  words: string;
}

const PLAIN: Record<string, [string, string]> = {
  robot: ["Upright", "Fell over"],
  person_in_cell: ["Clear", "Person in the cell"],
};

/** A reading's last part as a person would say it: `person_in_cell` as "Person in cell". */
export function indicatorLabel(signal: string): string {
  const last = signal.split("/").pop() ?? signal;
  const words = last.replaceAll("_", " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** What an indicator says for `value`; a value not yet read says so. */
export function indicatorLook(
  signal: string,
  value: number | null,
): IndicatorLook {
  const label = indicatorLabel(signal);
  const parts = signal.split("/");
  const last = parts[parts.length - 1] ?? "";
  const group = parts[parts.length - 2] ?? "";
  if (value === null) return { label, fine: true, words: "Not read yet" };
  const fine = value === 0;
  const [ok, bad] =
    PLAIN[last] ??
    (group === "fell" ? ["In place", "Fell off"] : ["Clear", "Alarm"]);
  if (fine) return { label, fine, words: ok };
  // A count of things that fell says how many.
  if (group === "fell" && value > 1 && Number.isInteger(value))
    return { label, fine, words: `${value} fell off` };
  return { label, fine, words: bad };
}

/** Every cell panel's settings, as made new for `type`. */
export function cellConfig(
  type: string,
  choice: { sensor?: string; camera?: string; signals?: string[] },
): Config {
  switch (type) {
    case RADAR:
      return { sensor: choice.sensor ?? "" };
    case LIDAR:
      return { camera: choice.camera ?? "" };
    default:
      return { signals: choice.signals ?? [] };
  }
}

/** A string setting, or "" when the panel's settings do not hold one. */
export function textSetting(config: Config, key: string): string {
  const value = config[key];
  return typeof value === "string" ? value : "";
}

/** A list of names setting, or none. */
export function namesSetting(config: Config, key: string): string[] {
  const value = config[key];
  return Array.isArray(value)
    ? value.filter((v): v is string => typeof v === "string")
    : [];
}
