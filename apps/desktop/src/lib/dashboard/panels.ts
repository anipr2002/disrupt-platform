/**
 * What a dashboard's panels are called, which moment they show, and which can be added
 * to a machine's dashboard now. Kept free of React so the rules can be tested.
 */

import type { PlotCursor } from "@/lib/scene/moment";
import { PANELS } from "@/panels/list";
import { headingOf } from "@/panels/registry";
import { type Node, type Panel, type PanelKind, panelsOf } from "./layout";

/** What each kind of panel is called, in the picker and on a tab with nothing chosen. */
export const KIND_TITLES: Record<PanelKind, string> = {
  scene: "Scene",
  plot: "Plot",
  camera: "Camera",
  control: "Control",
  log: "Log",
  readings: "Readings",
  raw_messages: "Raw messages",
  panel: "Panel",
  tab: "Tab",
};

/** What each kind of panel shows, in the picker. */
export const KIND_WORDS: Record<PanelKind, string> = {
  scene: "The machine in 3D, at the dashboard's moment",
  plot: "Signals over the dashboard's stretch of time",
  camera: "What a camera saw, at the dashboard's moment",
  control: "The controls of one component",
  log: "The machine's log over the stretch of time",
  readings: "Signals as exact numbers, at the dashboard's moment",
  raw_messages: "A topic's latest message, as it arrives",
  panel: "Any panel Foxglove has, by its type",
  tab: "Named tabs, each holding panels of its own",
};

/**
 * A panel's tab title: what it shows, else its kind. A plot of several signals is
 * named by its first and how many more, so the tab stays short; the whole list is in
 * its tooltip.
 */
export function panelTitle(panel: Panel): string {
  switch (panel.kind) {
    case "plot":
    case "readings": {
      const [first, ...rest] = panel.signals;
      if (!first) return KIND_TITLES[panel.kind];
      return rest.length === 0 ? first : `${first} and ${rest.length} more`;
    }
    case "camera":
      return panel.camera;
    case "control":
      return panel.component;
    case "raw_messages":
      return panel.topic;
    case "panel": {
      const { name, shows } = headingOf(PANELS, panel.type, panel.config);
      return shows ? `${name} · ${shows}` : name;
    }
    default:
      return KIND_TITLES[panel.kind];
  }
}

/**
 * A panel's tab heading in two parts: its name, quiet, and what it shows, such as
 * `Raw Messages` and `/odom`; or a title of its own and nothing beside it.
 */
export function panelHeading(panel: Panel): {
  name: string;
  shows: string | null;
} {
  switch (panel.kind) {
    case "panel":
      return headingOf(PANELS, panel.type, panel.config);
    case "plot":
    case "readings": {
      const [first, ...rest] = panel.signals;
      return {
        name: KIND_TITLES[panel.kind],
        shows: first
          ? rest.length
            ? `${first} +${rest.length}`
            : first
          : null,
      };
    }
    case "camera":
      return { name: KIND_TITLES.camera, shows: panel.camera || null };
    case "control":
      return { name: KIND_TITLES.control, shows: panel.component || null };
    case "raw_messages":
      return { name: KIND_TITLES.raw_messages, shows: panel.topic || null };
    default:
      return { name: KIND_TITLES[panel.kind], shows: null };
  }
}

/** A panel's tooltip: its kind and everything it shows. */
export function panelTooltip(panel: Panel): string {
  switch (panel.kind) {
    case "plot":
    case "readings":
      return panel.signals.length > 0
        ? `${KIND_TITLES[panel.kind]}: ${panel.signals.join(", ")}`
        : KIND_TITLES[panel.kind];
    case "camera":
      return `Camera: ${panel.camera}`;
    case "control":
      return `Control: ${panel.component}`;
    case "raw_messages":
      return `Raw messages: ${panel.topic}`;
    case "panel":
      return panelTitle(panel);
    case "tab":
      return panel.tabs.length === 1
        ? "Tab panel of 1 tab"
        : `Tab panel of ${panel.tabs.length} tabs`;
    default:
      return KIND_TITLES[panel.kind];
  }
}

/**
 * The moment the dashboard shows: under the pointer while it is over a plot, else the
 * strip of time's, which follows the machine live or stands where it was moved to.
 */
export function dashboardCursor(
  cursor: PlotCursor | null,
  pointerNs: bigint | null,
): PlotCursor | null {
  if (!cursor) return null;
  return pointerNs === cursor.pointerNs ? cursor : { ...cursor, pointerNs };
}

/**
 * The stretch readings are read over: the instant under the pointer, else the last
 * instant of the window, not its whole last column, which can hold several samples.
 */
export function readingStretch(
  cursor: PlotCursor | null,
): { t0Ns: bigint; t1Ns: bigint } | null {
  if (!cursor) return null;
  const at = cursor.pointerNs ?? cursor.t1Ns - BigInt(1);
  return { t0Ns: at, t1Ns: at };
}

/** The most Scene panels a dashboard may hold: each draws in 3D on its own. */
export const MOST_SCENES = 4;

/** What the machine open offers a new panel. */
export interface Offer {
  /** It has a scene: parts with frames, or something drawn. */
  framed: boolean;
  /** Cameras, by name. */
  cameras: readonly string[];
  /** Components that can be driven, by name; none while a recording plays. */
  drivable: readonly string[];
  /** It has a log. */
  logged: boolean;
  /** Whether it has signals to plot. */
  signals: boolean;
}

/** Whether a panel of `kind` can be added now, and why not when it cannot. */
export function canAdd(
  kind: PanelKind,
  offer: Offer,
  layout: Node | null,
): { ok: true } | { ok: false; why: string } {
  switch (kind) {
    case "scene": {
      if (!offer.framed)
        return { ok: false, why: "No part of this machine has a frame" };
      const scenes = panelsOf(layout).filter((p) => p.kind === "scene").length;
      return scenes >= MOST_SCENES
        ? {
            ok: false,
            why: `A dashboard draws at most ${MOST_SCENES} Scenes at once`,
          }
        : { ok: true };
    }
    case "camera":
      return offer.cameras.length > 0
        ? { ok: true }
        : { ok: false, why: "This machine has no camera" };
    case "control":
      return offer.drivable.length > 0
        ? { ok: true }
        : { ok: false, why: "Nothing here can be driven now" };
    case "log":
      return offer.logged
        ? { ok: true }
        : { ok: false, why: "This app cannot reach this machine's log" };
    case "plot":
    case "readings":
      return offer.signals
        ? { ok: true }
        : { ok: false, why: "No signals have been read yet" };
    case "raw_messages":
      return { ok: false, why: "Only a ROS bridge's topics have messages" };
    case "panel":
    case "tab":
      return { ok: true };
  }
}

/**
 * A fresh id for a panel, unlike any the dashboard holds: `base` itself, such as its
 * kind or type, written with only what an id may hold, or that with a few random
 * letters after it.
 */
export function freshPanelId(
  base: string,
  layout: Node | null,
  random: () => string,
): string {
  const taken = new Set(panelsOf(layout).map((p) => p.id));
  const plain =
    base
      .replace(/[^A-Za-z0-9_-]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .toLowerCase()
      .slice(0, 48) || "panel";
  if (!taken.has(plain)) return plain;
  for (;;) {
    const id = `${plain}-${random().slice(0, 8)}`;
    if (!taken.has(id)) return id;
  }
}
