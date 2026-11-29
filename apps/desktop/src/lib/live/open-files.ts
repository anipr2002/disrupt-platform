"use client";

/**
 * Recordings chosen in the desktop app: with the system's file dialog
 * (`tauri-plugin-dialog`), or dropped on the window, whose paths Tauri hands the page.
 * The paths go to the engine over the data link; nothing here reads a file. In a plain
 * browser neither is offered, since a browser gives a dropped file's name, never its
 * place, and the engine needs the place.
 */

import { useEffect, useRef } from "react";

/** The extensions of the recordings the engine opens. */
export const RECORDING_EXTENSIONS = ["mcap", "bag", "db3", "ulg"] as const;

/** Whether this page runs in the desktop app, where files can be chosen and dropped. */
export function inDesktop(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Recordings chosen with the system's dialog; none when it is closed. */
export async function chooseRecordings(): Promise<string[]> {
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({
    multiple: true,
    directory: false,
    title: "Open recordings",
    filters: [{ name: "Recordings", extensions: [...RECORDING_EXTENSIONS] }],
  });
  if (picked === null) return [];
  return Array.isArray(picked) ? picked : [picked];
}

/**
 * Calls `onPaths` with the paths of files dropped anywhere on the window, in the
 * desktop app; does nothing in a browser.
 */
export function useDroppedFiles(onPaths: (paths: string[]) => void): void {
  const latest = useRef(onPaths);
  latest.current = onPaths;
  useEffect(() => {
    if (!inDesktop()) return;
    let stop: (() => void) | null = null;
    let gone = false;
    void import("@tauri-apps/api/webview").then(({ getCurrentWebview }) =>
      getCurrentWebview()
        .onDragDropEvent((event) => {
          if (event.payload.type === "drop" && event.payload.paths.length > 0)
            latest.current(event.payload.paths);
        })
        .then((unlisten) => {
          if (gone) unlisten();
          else stop = unlisten;
        }),
    );
    return () => {
      gone = true;
      stop?.();
    };
  }, []);
}
