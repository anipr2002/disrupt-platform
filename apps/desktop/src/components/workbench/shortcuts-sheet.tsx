"use client";

import { Dialog } from "@base-ui/react/dialog";
import { useEffect, useMemo, useRef } from "react";
import { isShortcutsKey, shortcutGroups } from "@/lib/workbench/shortcuts";
import { APP_VERSION } from "@/lib/workbench/version";
import { BrandMark } from "../ui/brand-mark";
import { FLOATING, FOCUS, NUMBER } from "../ui/styles";

/**
 * Every keyboard shortcut on one sheet, opened with "?" from anywhere but a text
 * field, and from the command palette. Opened from the keyboard, so it appears at once.
 */
export function ShortcutsSheet({
  mac,
  viamPages,
  open,
  onOpenChange,
}: {
  mac: boolean;
  /** Whether the pages only a Viam machine has are shown, with their shortcuts. */
  viamPages: boolean;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !isShortcutsKey(event)) return;
      const target = event.target as HTMLElement | null;
      if (
        target?.closest(
          "input, textarea, select, [contenteditable=true], .xterm",
        )
      )
        return;
      event.preventDefault();
      onOpenChange(!open);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onOpenChange]);

  const groups = useMemo(
    () => shortcutGroups(mac, viamPages),
    [mac, viamPages],
  );
  // The sheet itself takes the keyboard, so nothing in it looks chosen.
  const popup = useRef<HTMLDivElement>(null);

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="fixed inset-0 bg-zinc-900/10" />
        <Dialog.Popup
          ref={popup}
          initialFocus={popup}
          data-testid="shortcuts"
          className={`fixed top-[10vh] left-1/2 flex max-h-[80vh] w-[40rem] max-w-[calc(100vw-2rem)] -translate-x-1/2 flex-col overflow-hidden rounded-[20px] bg-white text-[13px] tracking-tight text-zinc-900 outline-none ${FLOATING}`}
        >
          <div className="flex h-12 shrink-0 items-center justify-between border-b border-zinc-100 px-5">
            <Dialog.Title className="text-[14px] font-semibold tracking-tighter">
              Keyboard shortcuts
            </Dialog.Title>
            <Dialog.Close
              className={`rounded-full px-2 py-1 text-[12px] text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700 ${FOCUS}`}
            >
              Esc
            </Dialog.Close>
          </div>
          <div className="grid min-h-0 grid-cols-1 gap-x-8 gap-y-5 overflow-y-auto px-5 py-4 sm:grid-cols-2">
            {groups.map((group) => (
              <section key={group.title} aria-label={group.title}>
                <h3 className="mb-1.5 text-xs text-zinc-400">{group.title}</h3>
                <dl className="flex flex-col">
                  {group.shortcuts.map((shortcut) => (
                    <div
                      key={shortcut.does}
                      className="flex min-h-7 items-center gap-3 py-0.5"
                    >
                      <dt className="flex shrink-0 gap-1">
                        {shortcut.keys.map((key) => (
                          <kbd
                            key={key}
                            className="inline-flex h-5 min-w-5 items-center justify-center rounded-md bg-zinc-100 px-1.5 font-sans text-[11px] text-zinc-600"
                          >
                            {key}
                          </kbd>
                        ))}
                      </dt>
                      <dd className="min-w-0 text-pretty text-zinc-700">
                        {shortcut.does}
                      </dd>
                    </div>
                  ))}
                </dl>
              </section>
            ))}
          </div>
          <div
            data-testid="about"
            className="flex h-10 shrink-0 items-center gap-2 border-t border-zinc-100 px-5 text-xs text-zinc-500"
          >
            <BrandMark className="h-4" />
            <span className="font-medium text-zinc-900">Disrupt</span>
            <span className={NUMBER}>{APP_VERSION}</span>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
