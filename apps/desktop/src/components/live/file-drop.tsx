"use client";

import { useEffect, useState } from "react";
import { inDesktop } from "@/lib/live/open-files";
import { sourceTitle } from "@/lib/live/recent-bridges";

type Over = { desktop: true; title: string } | { desktop: false };

/**
 * What dragging files over the window means, shown while they are over it: in the
 * desktop app the page is outlined in indigo and says which files a drop opens (the
 * workbench opens them); in a browser, which hands over a dropped file's name and
 * never its place, it says to type the path instead, and the drop is refused so the
 * browser does not leave the app to show the file.
 */
export function FileDrop() {
  const [over, setOver] = useState<Over | null>(null);

  useEffect(() => {
    if (inDesktop()) {
      let stop: (() => void) | null = null;
      let gone = false;
      void import("@tauri-apps/api/webview").then(({ getCurrentWebview }) =>
        getCurrentWebview()
          .onDragDropEvent((event) => {
            const payload = event.payload;
            if (payload.type === "enter" && payload.paths.length > 0)
              setOver({
                desktop: true,
                title: sourceTitle("files", payload.paths.join("\n")),
              });
            else if (payload.type === "leave" || payload.type === "drop")
              setOver(null);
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
    }
    // Enter and leave fire for every element crossed; count them to know when the
    // files have left the window.
    let depth = 0;
    const carriesFiles = (event: DragEvent) =>
      event.dataTransfer?.types.includes("Files") ?? false;
    const enter = (event: DragEvent) => {
      if (!carriesFiles(event)) return;
      depth += 1;
      setOver({ desktop: false });
    };
    const overWindow = (event: DragEvent) => {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      if (event.dataTransfer) event.dataTransfer.dropEffect = "none";
    };
    const leave = (event: DragEvent) => {
      if (!carriesFiles(event)) return;
      depth = Math.max(0, depth - 1);
      if (depth === 0) setOver(null);
    };
    const drop = (event: DragEvent) => {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      depth = 0;
      setOver(null);
    };
    window.addEventListener("dragenter", enter);
    window.addEventListener("dragover", overWindow);
    window.addEventListener("dragleave", leave);
    window.addEventListener("drop", drop);
    return () => {
      window.removeEventListener("dragenter", enter);
      window.removeEventListener("dragover", overWindow);
      window.removeEventListener("dragleave", leave);
      window.removeEventListener("drop", drop);
    };
  }, []);

  if (!over) return null;
  return (
    <div
      data-testid="file-drop"
      aria-live="polite"
      className={
        over.desktop
          ? "pointer-events-none fixed inset-2 z-50 grid place-items-center rounded-2xl bg-indigo-50/90 ring-2 ring-indigo-400 backdrop-blur-[2px]"
          : "pointer-events-none fixed inset-2 z-50 grid place-items-center rounded-2xl bg-white/90 ring-2 ring-zinc-300 backdrop-blur-[2px]"
      }
    >
      <div className="max-w-sm px-6 text-center text-[13px] tracking-tight">
        {over.desktop ? (
          <>
            <p className="text-base font-semibold tracking-tighter text-indigo-900">
              Drop to open
            </p>
            <p className="mt-1 truncate text-indigo-700">{over.title}</p>
          </>
        ) : (
          <>
            <p className="text-base font-semibold tracking-tighter text-zinc-900">
              Open files by their path
            </p>
            <p className="mt-1 text-pretty text-zinc-500">
              A browser gives the app a dropped file&apos;s name, not where it
              is. Type its path under Open a recording, or use the desktop app.
            </p>
          </>
        )}
      </div>
    </div>
  );
}
