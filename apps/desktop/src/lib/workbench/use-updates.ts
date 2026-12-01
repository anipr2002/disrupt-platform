"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { inDesktop } from "@/lib/live/open-files";
import {
  type FoundUpdate,
  NO_UPDATE,
  restartToUpdate,
  type Updater,
  type UpdateState,
  watchForUpdates,
} from "./updates";

/** Tauri's updater and process plugins, loaded only in the desktop app. */
const tauriUpdater: Updater = {
  async check() {
    const { check } = await import("@tauri-apps/plugin-updater");
    const update = await check();
    if (!update) return null;
    return {
      version: update.version,
      download: () => update.download(),
      install: () => update.install(),
    };
  },
  async restart() {
    const { relaunch } = await import("@tauri-apps/plugin-process");
    await relaunch();
  },
};

/**
 * The app's update, once one is downloaded, and the restart that installs it. In a
 * browser there is none: the page is updated by reloading it.
 */
export function useUpdates(): {
  state: UpdateState;
  /** Installs the update and restarts, unless `held`. */
  restart: (held: boolean) => void;
} {
  const [state, setState] = useState<UpdateState>(NO_UPDATE);
  const found = useRef<FoundUpdate | null>(null);
  useEffect(() => {
    if (!inDesktop()) return;
    return watchForUpdates(tauriUpdater, (update) => {
      found.current = update;
      setState({ kind: "ready", version: update.version });
    });
  }, []);
  const restart = useCallback((held: boolean) => {
    if (found.current)
      void restartToUpdate(found.current, tauriUpdater, held, setState);
  }, []);
  return { state, restart };
}
