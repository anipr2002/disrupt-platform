"use client";

import { useVirtualizer } from "@tanstack/react-virtual";
import { clsx } from "clsx";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  isHidden,
  shownRows,
  type TreeNode,
  treeKey,
} from "@/lib/scene/world-tree";
import { EyeIcon } from "../icons/bulk/eye";
import { EyeDisableIcon } from "../icons/bulk/eye-disable";
import { TriangleArrowRight2Icon } from "../icons/bulk/triangle-arrow-right-2";
import { FOCUS } from "../ui/styles";

const ROW_HEIGHT = 28;
/** How far each level of the tree is set in, in pixels. */
const INDENT = 12;

/** The tree's element id, for the button that shows and hides it. */
export const WORLD_TREE_ID = "scene-world";

interface Props {
  nodes: readonly TreeNode[];
  selected: string | null;
  /** What is being measured from and to, marked in the tree. */
  measured: readonly string[];
  /** What the person hid, by id; what hangs under it is hidden too. */
  hidden: ReadonlySet<string>;
  /** Frames build mode changed and has not saved, by name, marked as not saved. */
  unsaved?: ReadonlySet<string>;
  /** `add` is true with Shift held: measure to it rather than select it. */
  onSelect: (id: string, add: boolean) => void;
  onHide: (id: string) => void;
  /** Lines the layers say, under the tree. */
  children?: React.ReactNode;
}

/**
 * The World tree: every frame under its parent, each part's shapes, and what each
 * layer shows, each with an eye to hide it. One row is selected, here and in the view
 * alike. The tree takes the keyboard as one control, the selected row following the
 * arrows; long trees are drawn a screenful at a time.
 */
export function WorldTree({
  nodes,
  selected,
  measured,
  hidden,
  unsaved,
  onSelect,
  onHide,
  children,
}: Props) {
  const scroller = useRef<HTMLDivElement>(null);
  const [folded, setFolded] = useState<ReadonlySet<string>>(() => new Set());
  const byId = useMemo(() => new Map(nodes.map((n) => [n.id, n])), [nodes]);
  const rows = useMemo(() => shownRows(nodes, folded), [nodes, folded]);
  const list = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 12,
  });

  // Something selected in the view that is folded away is shown, and scrolled to.
  useEffect(() => {
    if (!selected) return;
    const node = byId.get(selected);
    if (!node) return;
    const closed: string[] = [];
    for (let at = node.parent; at !== null; at = byId.get(at)?.parent ?? null) {
      if (folded.has(at)) closed.push(at);
    }
    if (closed.length > 0) {
      setFolded((current) => {
        const next = new Set(current);
        for (const id of closed) next.delete(id);
        return next;
      });
      return;
    }
    const index = rows.findIndex((row) => row.id === selected);
    // Scrolled only when out of sight: a scroll lays the page out and draws the tree
    // again, which a pick in the view should not wait for.
    const box = scroller.current;
    if (index < 0 || !box) return;
    const top = index * ROW_HEIGHT;
    if (
      top < box.scrollTop ||
      top + ROW_HEIGHT > box.scrollTop + box.clientHeight
    )
      list.scrollToIndex(index, { align: "auto" });
  }, [selected, byId, folded, rows, list]);

  const fold = (id: string, on: boolean) =>
    setFolded((current) => {
      if (current.has(id) === on) return current;
      const next = new Set(current);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });

  const onKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    const move = treeKey(rows, selected, folded, event.key);
    if (!move) return;
    event.preventDefault();
    event.stopPropagation();
    switch (move.kind) {
      case "select":
        onSelect(move.id, false);
        return;
      case "fold":
        fold(move.id, true);
        return;
      case "unfold":
        fold(move.id, false);
        return;
      case "hide":
        onHide(move.id);
        return;
    }
  };

  const active = rows.findIndex((row) => row.id === selected);

  return (
    <nav
      id={WORLD_TREE_ID}
      aria-label="World"
      className="flex h-full w-64 flex-col border-r border-zinc-100"
    >
      <h2 className="px-4 pt-3 pb-2 text-[13px] font-semibold tracking-tighter text-zinc-900">
        World
      </h2>
      <div
        ref={scroller}
        role="tree"
        aria-label="World"
        data-testid="scene-frames"
        tabIndex={0}
        aria-activedescendant={active >= 0 ? `scene-row-${active}` : undefined}
        onKeyDown={onKeyDown}
        className={clsx(
          "min-h-0 flex-1 overflow-y-auto rounded-sm px-2 pb-2",
          FOCUS,
        )}
      >
        <div className="relative" style={{ height: list.getTotalSize() }}>
          {list.getVirtualItems().map((item) => {
            const row = rows[item.index];
            const on = row.id === selected;
            const mark = measured.indexOf(row.id);
            const ownHidden = hidden.has(row.id);
            const dimmed = !ownHidden && isHidden(row.id, byId, hidden);
            const open = row.children && !folded.has(row.id);
            return (
              // biome-ignore lint/a11y/useKeyWithClickEvents: the tree takes the keys for every row, which follow its active descendant
              <div
                key={row.id}
                id={`scene-row-${item.index}`}
                role="treeitem"
                tabIndex={-1}
                aria-label={row.name}
                aria-level={row.depth + 1}
                aria-selected={on}
                aria-expanded={row.children ? open : undefined}
                data-id={row.id}
                data-hidden={ownHidden || dimmed}
                onClick={(event) => onSelect(row.id, event.shiftKey)}
                title={on ? "Shift-click another to measure to it" : undefined}
                className={clsx(
                  "group absolute inset-x-0 flex cursor-default items-center outline-none gap-1 rounded-lg pr-1 text-[13px] select-none",
                  on
                    ? "bg-indigo-50 text-indigo-700"
                    : mark >= 0
                      ? "text-indigo-700 hover:bg-zinc-50"
                      : "text-zinc-600 hover:bg-zinc-50 hover:text-zinc-900",
                  (ownHidden || dimmed) && !on && "text-zinc-400",
                )}
                style={{
                  height: ROW_HEIGHT,
                  top: item.start,
                  paddingLeft: 4 + row.depth * INDENT,
                }}
              >
                {row.children ? (
                  <button
                    type="button"
                    tabIndex={-1}
                    aria-label={
                      open ? `Fold ${row.name}` : `Unfold ${row.name}`
                    }
                    onClick={(event) => {
                      event.stopPropagation();
                      fold(row.id, !!open);
                    }}
                    className="grid size-4 shrink-0 place-items-center rounded text-zinc-400 hover:text-zinc-700"
                  >
                    <TriangleArrowRight2Icon
                      className={clsx("size-2.5", open && "rotate-90")}
                    />
                  </button>
                ) : (
                  <span aria-hidden className="w-4 shrink-0" />
                )}
                <span className="truncate">{row.name}</span>
                {row.kind && (
                  <span
                    className={clsx(
                      "shrink-0",
                      on ? "text-indigo-400" : "text-zinc-400",
                    )}
                  >
                    {row.kind}
                  </span>
                )}
                {row.id.startsWith("f:") && unsaved?.has(row.name) && (
                  <span
                    data-testid="tree-unsaved"
                    title="Not saved"
                    className="shrink-0 text-xs text-zinc-500"
                  >
                    <span
                      aria-hidden
                      className="mr-1 inline-block size-1.5 -translate-y-px rounded-full bg-zinc-900"
                    />
                    not saved
                  </span>
                )}
                {mark >= 0 && (
                  <span className="shrink-0 text-xs text-indigo-500">
                    {mark === 0 ? "from" : "to"}
                  </span>
                )}
                <button
                  type="button"
                  tabIndex={-1}
                  aria-label={`${ownHidden ? "Show" : "Hide"} ${row.name}`}
                  aria-pressed={ownHidden}
                  title={`${ownHidden ? "Show" : "Hide"} (H)`}
                  onClick={(event) => {
                    event.stopPropagation();
                    onHide(row.id);
                  }}
                  className={clsx(
                    "ml-auto grid size-6 shrink-0 place-items-center rounded-md text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700",
                    ownHidden
                      ? "opacity-100"
                      : "opacity-0 group-hover:opacity-100 focus-visible:opacity-100",
                  )}
                >
                  {ownHidden ? (
                    <EyeDisableIcon className="size-3.5" />
                  ) : (
                    <EyeIcon className="size-3.5" />
                  )}
                </button>
              </div>
            );
          })}
        </div>
      </div>
      {children}
    </nav>
  );
}
