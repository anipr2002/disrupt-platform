/**
 * The window's part of a video export in a browser: playback stepped is taken in by
 * the panels' session, the panels' asks are waited on, and the dashboard is painted at
 * the video's size. Needs a document, so it is exercised by the end-to-end tests; the
 * order of things is in `run.ts`, tested on its own.
 */

import type { SourceSession } from "../live/panel-data";
import { paintElement } from "./paint";
import { settleAsks, type Window } from "./run";

const nextFrame = () =>
  new Promise<number>((resolve) => requestAnimationFrame(resolve));

/** The browser's window for exporting `root`, the dashboard, at `width` × `height`. */
export function browserWindow(
  root: () => HTMLElement | null,
  session: SourceSession,
  width: number,
  height: number,
): Window {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const g = canvas.getContext("2d", { willReadFrequently: true });
  return {
    stepped(playback, epoch) {
      // A step back seeks, which comes with a new epoch and restarts every panel.
      session.noteEpoch(epoch);
      session.notePlayback(playback);
    },
    settle(markMs) {
      // The panels in the video: those the dashboard's grid shows.
      const ids = new Set(
        [...(root()?.querySelectorAll("[data-panel-id]") ?? [])].map(
          (element) => element.getAttribute("data-panel-id") ?? "",
        ),
      );
      return settleAsks(session.asks, markMs, nextFrame, 2, (panel) =>
        ids.has(panel),
      );
    },
    async paint() {
      const element = root();
      if (!element) throw new Error("the dashboard is no longer shown");
      if (!g) throw new Error("this window cannot draw a frame");
      await paintElement(element, g, width, height);
      return g.getImageData(0, 0, width, height).data;
    },
    now: () => performance.now(),
    pause: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
  };
}
