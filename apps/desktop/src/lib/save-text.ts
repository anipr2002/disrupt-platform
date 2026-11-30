/**
 * Text a person keeps as a file, such as a dashboard exported as a Foxglove layout.
 *
 * The desktop app's window does not download: a link with `download` does nothing
 * there. So in the app the system's save dialog asks where (`tauri-plugin-dialog`), and
 * the text is written there through `tauri-plugin-fs`, which may write only to a place
 * the dialog was given (the window's capabilities grant no folder of their own). In a
 * browser the text is downloaded.
 */

import { inDesktop } from "./live/open-files";

/** What the save dialog offers to save as, as Tauri's dialog filters it. */
export interface FileKind {
  name: string;
  extensions: string[];
}

/** Foxglove's layout files. */
export const LAYOUT_FILE: FileKind = {
  name: "Foxglove layout",
  extensions: ["json"],
};

/**
 * Saves `text` as `fileName`, of `kind`. In the desktop app, resolves to where it was
 * written, or null when the dialog was closed; in a browser, to the name it was
 * downloaded as.
 */
export async function saveText(
  fileName: string,
  text: string,
  kind: FileKind,
  desktop: boolean = inDesktop(),
): Promise<string | null> {
  if (desktop) {
    const { save } = await import("@tauri-apps/plugin-dialog");
    const path = await save({
      title: "Export layout",
      defaultPath: fileName,
      filters: [kind],
    });
    if (path === null) return null;
    const { writeTextFile } = await import("@tauri-apps/plugin-fs");
    await writeTextFile(path, text);
    return path;
  }
  const url = URL.createObjectURL(
    new Blob([text], { type: "application/json" }),
  );
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = fileName;
  anchor.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  return fileName;
}
