/**
 * Updates of the desktop app.
 *
 * Each release on GitHub carries a signed bundle per platform and `latest.json`, which
 * names the newest version (`.github/workflows/release.yml`). The app asks for it a
 * while after it starts and every few hours after that; a newer version is downloaded
 * at once and checked against the updater key in `tauri.conf.json`, and then waits.
 * Installing it ends the app, and with it every connection and recording, so it is
 * installed only when the person asks, and never while Stop is on screen: a robot
 * that can move must never lose its Stop to an update.
 *
 * Nothing is said while there is nothing to do: a check that fails (no network, no
 * release yet) is tried again at the next one.
 */

import type { MachineStatus } from "@/lib/datalink/client";
import type { BridgeStatus } from "@/lib/live/bridge";
import { canAct } from "@/lib/live/panel-act";
import { stopOffered } from "./machine";

/** A release newer than this app, as the updater found it. */
export interface FoundUpdate {
  version: string;
  /** Fetches the bundle and checks its signature, without installing it. */
  download(): Promise<void>;
  /** Puts the downloaded bundle in place of this app; it runs from the next start. */
  install(): Promise<void>;
}

/** What the app asks of Tauri's updater and process plugins. */
export interface Updater {
  /** The newest release when it is newer than this app; null when this is the newest. */
  check(): Promise<FoundUpdate | null>;
  /** Ends the app and starts it again, from the installed bundle. */
  restart(): Promise<void>;
}

export type UpdateState =
  | { kind: "none" }
  /** Downloaded and checked, waiting for the person. */
  | { kind: "ready"; version: string }
  | { kind: "installing"; version: string }
  /** Installing failed; the person may try again. */
  | { kind: "failed"; version: string; reason: string };

export const NO_UPDATE: UpdateState = { kind: "none" };

/** How long after the app starts it first asks, so the ask never slows connecting. */
export const FIRST_CHECK_MS = 30_000;

/** How often it asks again while nothing has been found. */
export const CHECK_EVERY_MS = 6 * 60 * 60 * 1000;

/** The timers the watcher uses; tests give their own. */
export interface Timers {
  set(run: () => void, ms: number): unknown;
  clear(handle: unknown): void;
}

const REAL_TIMERS: Timers = {
  set: (run, ms) => setTimeout(run, ms),
  clear: (handle) => clearTimeout(handle as ReturnType<typeof setTimeout>),
};

/**
 * Asks for a newer release, first after `FIRST_CHECK_MS` and then every
 * `CHECK_EVERY_MS`, downloads the first one found and hands it to `onReady`. Asks no
 * more once one is ready: a later release waits for the next start. Returns a function
 * that stops asking, and stops a download under way from being handed over.
 */
export function watchForUpdates(
  updater: Updater,
  onReady: (found: FoundUpdate) => void,
  timers: Timers = REAL_TIMERS,
): () => void {
  let stopped = false;
  let timer: unknown = null;
  const later = (ms: number) => {
    if (!stopped) timer = timers.set(ask, ms);
  };
  async function ask() {
    timer = null;
    try {
      const found = await updater.check();
      if (stopped) return;
      if (!found) return later(CHECK_EVERY_MS);
      await found.download();
      if (!stopped) onReady(found);
    } catch {
      // No network, no release yet, or a bundle whose signature is not ours: there is
      // nothing the person can do about it, so ask again later.
      later(CHECK_EVERY_MS);
    }
  }
  later(FIRST_CHECK_MS);
  return () => {
    stopped = true;
    if (timer !== null) timers.clear(timer);
  };
}

/**
 * Whether restarting must wait: while Stop is on screen for a machine that can move,
 * and while a ROS source this app can publish on is open, whichever page is shown,
 * since restarting would take its Stop away.
 */
export function restartHeld(
  status: MachineStatus | null,
  source: Pick<BridgeStatus, "kind" | "state"> | null,
): boolean {
  return (
    stopOffered(status) ||
    (source !== null && canAct(source.kind) && source.state !== "idle")
  );
}

/**
 * Installs `found` and restarts the app into it, telling `onChange` as it goes. Does
 * nothing when `held`. Resolves once the app is restarting, or once it has failed.
 */
export async function restartToUpdate(
  found: FoundUpdate,
  updater: Updater,
  held: boolean,
  onChange: (state: UpdateState) => void,
): Promise<void> {
  if (held) return;
  const version = found.version;
  onChange({ kind: "installing", version });
  try {
    await found.install();
    await updater.restart();
  } catch (error) {
    onChange({
      kind: "failed",
      version,
      reason: error instanceof Error ? error.message : String(error),
    });
  }
}

/** The line the sidebar shows for `state`, or null when it shows none. */
export function updateWords(
  state: UpdateState,
  held: boolean,
): { text: string; action: string | null } | null {
  switch (state.kind) {
    case "none":
      return null;
    case "ready":
      return held
        ? {
            text: `Version ${state.version} is ready. Disconnect to restart.`,
            action: null,
          }
        : {
            text: `Version ${state.version} is ready`,
            action: "Restart to update",
          };
    case "installing":
      return { text: `Updating to ${state.version}`, action: null };
    case "failed":
      return {
        text: `Could not update to ${state.version}: ${state.reason}`,
        action: held ? null : "Try again",
      };
  }
}
