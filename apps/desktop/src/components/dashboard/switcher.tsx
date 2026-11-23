"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import { useEffect, useState } from "react";
import { type Dashboard, LONGEST_NAME } from "@/lib/dashboard/layout";
import { CheckIcon } from "../icons/bulk.generated";
import { FLOATING, FOCUS, HAIRLINE, PILL_BUTTON, PRESS } from "../ui/styles";

const POPUP = `w-72 origin-(--transform-origin) rounded-[20px] bg-white p-2 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`;
const ROW = `flex h-8 w-full items-center gap-2 rounded-xl px-2.5 text-left hover:bg-zinc-50 ${FOCUS}`;
const QUIET = `h-7 rounded-full px-2.5 text-zinc-600 hover:bg-zinc-100 hover:text-zinc-900 ${PRESS} ${FOCUS}`;

/**
 * The machine's dashboards, the one shown named on its button: switch to another, make
 * a new one, and rename, copy or delete the one shown. Deleting asks once more, beside
 * the button that asked.
 */
export function DashboardSwitcher({
  dashboards,
  shown,
  onShow,
  onNew,
  onRename,
  onDuplicate,
  onDelete,
}: {
  dashboards: readonly Dashboard[];
  shown: Dashboard | null;
  onShow: (id: string) => void;
  onNew: () => void;
  onRename: (name: string) => void;
  onDuplicate: () => void;
  onDelete: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [renaming, setRenaming] = useState(false);
  const [name, setName] = useState("");
  const [deleting, setDeleting] = useState(false);

  useEffect(() => {
    if (!open) {
      setRenaming(false);
      setDeleting(false);
    }
  }, [open]);

  const close = () => setOpen(false);

  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger
        data-testid="dashboard-switcher"
        className={clsx(
          PILL_BUTTON,
          HAIRLINE,
          "min-w-0 gap-1.5 px-3 font-medium text-zinc-900 hover:bg-zinc-50",
        )}
      >
        <span className="truncate">{shown?.name ?? "Dashboards"}</span>
        <span className="text-zinc-400 tabular-nums">{dashboards.length}</span>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner
          side="bottom"
          align="start"
          sideOffset={6}
          className="z-50"
        >
          <Popover.Popup data-testid="dashboard-list" className={POPUP}>
            <Popover.Title className="sr-only">Dashboards</Popover.Title>
            <ul className="flex max-h-72 flex-col overflow-y-auto">
              {dashboards.map((dashboard) => (
                <li key={dashboard.id}>
                  <button
                    type="button"
                    data-testid="dashboard-choice"
                    aria-current={dashboard.id === shown?.id || undefined}
                    onClick={() => {
                      onShow(dashboard.id);
                      close();
                    }}
                    className={ROW}
                  >
                    <span className="min-w-0 flex-1 truncate">
                      {dashboard.name}
                    </span>
                    {dashboard.id === shown?.id && (
                      <CheckIcon className="size-3.5 text-indigo-500" />
                    )}
                  </button>
                </li>
              ))}
            </ul>
            <div className="mt-1 flex flex-col gap-1 border-t border-zinc-100 pt-2">
              {renaming && shown ? (
                <form
                  className="flex items-center gap-1.5 px-1"
                  onSubmit={(event) => {
                    event.preventDefault();
                    const trimmed = name.trim();
                    if (trimmed) onRename(trimmed);
                    close();
                  }}
                >
                  <input
                    // biome-ignore lint/a11y/noAutofocus: asked for by pressing Rename
                    autoFocus
                    aria-label="Dashboard name"
                    value={name}
                    maxLength={LONGEST_NAME}
                    onChange={(event) => setName(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === "Escape") {
                        event.preventDefault();
                        event.stopPropagation();
                        setRenaming(false);
                      }
                    }}
                    className={`h-8 min-w-0 flex-1 rounded-lg bg-zinc-100 px-2.5 ${FOCUS}`}
                  />
                  <button type="submit" className={QUIET}>
                    Rename
                  </button>
                </form>
              ) : deleting && shown ? (
                <div className="flex items-center gap-1.5 px-1">
                  <span className="min-w-0 flex-1 truncate text-zinc-700">
                    Delete {shown.name}?
                  </span>
                  <button
                    type="button"
                    onClick={() => setDeleting(false)}
                    className={QUIET}
                  >
                    Keep
                  </button>
                  <button
                    type="button"
                    data-testid="dashboard-delete-confirm"
                    onClick={() => {
                      onDelete();
                      close();
                    }}
                    className={`h-7 rounded-full bg-red-600 px-2.5 font-medium text-white hover:bg-red-500 ${PRESS} ${FOCUS}`}
                  >
                    Delete
                  </button>
                </div>
              ) : (
                <div className="flex flex-wrap items-center gap-1 px-1">
                  <button
                    type="button"
                    onClick={() => {
                      onNew();
                      close();
                    }}
                    className={QUIET}
                  >
                    New
                  </button>
                  {shown && (
                    <>
                      <button
                        type="button"
                        onClick={() => {
                          setName(shown.name);
                          setRenaming(true);
                        }}
                        className={QUIET}
                      >
                        Rename
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          onDuplicate();
                          close();
                        }}
                        className={QUIET}
                      >
                        Duplicate
                      </button>
                      <button
                        type="button"
                        onClick={() => setDeleting(true)}
                        className={QUIET}
                      >
                        Delete
                      </button>
                    </>
                  )}
                </div>
              )}
            </div>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
