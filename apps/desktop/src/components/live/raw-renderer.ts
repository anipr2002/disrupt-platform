/**
 * Draws a message's rows (`lib/live/tree.ts`) into the page, outside React: a topic's
 * latest message changes as fast as it arrives, and React does not re-run for it
 * (rule 6 of `docs/plan.md`). Each row keeps its element from one message to the next,
 * so only the values that changed are written, and folding, unfolding and showing more
 * are clicks on the tree, not state in React.
 */

import type { MessageNode } from "@/lib/live/bridge";
import {
  arrayOfMore,
  EMPTY_TREE,
  rowsOf,
  showMore,
  shownOf,
  type TreeRow,
  type TreeState,
  toggle,
} from "@/lib/live/tree";
import { FOCUS, NUMBER } from "../ui/styles";

/** How far each level is indented, in CSS pixels. */
const INDENT = 14;

interface RowParts {
  row: HTMLElement;
  fold: HTMLButtonElement | null;
  label: HTMLElement;
  value: HTMLElement;
  kind: string;
  /** What was written last, so nothing unchanged is written again. */
  shown: string;
  open: boolean | null;
}

const ROW =
  "flex h-6 min-w-0 items-center gap-1 pr-3 text-[12px] leading-none whitespace-nowrap";
const VALUE_LOOK: Record<string, string> = {
  number: `text-zinc-900 ${NUMBER}`,
  "byte-row": `text-zinc-900 ${NUMBER}`,
  string: "text-zinc-900 truncate",
  bool: "text-zinc-600",
  null: "text-zinc-400",
  array: "text-zinc-400",
  bytes: "text-zinc-400",
  message: "text-zinc-400",
};

export class RawRenderer {
  private message: MessageNode | null = null;
  private state: TreeState = EMPTY_TREE;
  private readonly parts = new Map<string, RowParts>();
  private order = "";

  constructor(
    private readonly root: HTMLElement,
    /** A fresh copy of the fold icon, drawn by React once and cloned here. */
    private readonly icon: () => Node | null,
    /** Told when the person asks for more of an array, so it can be fetched. */
    private readonly onState: (state: TreeState) => void,
  ) {
    root.addEventListener("click", this.click);
  }

  /** What the person folded, unfolded and opened, for asking the data link. */
  get tree(): TreeState {
    return this.state;
  }

  /** Draws `message`, keeping what was folded and unfolded. */
  show(message: MessageNode): void {
    this.message = message;
    this.draw();
  }

  /** Takes the tree out of the page. */
  clear(): void {
    this.message = null;
    this.parts.clear();
    this.order = "";
    this.root.replaceChildren();
  }

  dispose(): void {
    this.root.removeEventListener("click", this.click);
    this.clear();
  }

  private draw(): void {
    const message = this.message;
    if (!message) return;
    const rows = rowsOf(message, this.state);
    const seen = new Set<string>();
    const elements: HTMLElement[] = [];
    for (const row of rows) {
      seen.add(row.key);
      const parts = this.partsFor(row);
      this.write(parts, row);
      elements.push(parts.row);
    }
    for (const key of [...this.parts.keys()]) {
      if (!seen.has(key)) this.parts.delete(key);
    }
    const order = rows.map((row) => row.key).join("\n");
    if (order !== this.order) {
      this.order = order;
      this.root.replaceChildren(...elements);
    }
  }

  private partsFor(row: TreeRow): RowParts {
    const known = this.parts.get(row.key);
    if (known && known.kind === row.kind) return known;
    const element = document.createElement("div");
    element.dataset.key = row.key;
    element.dataset.kind = row.kind;
    element.setAttribute("role", "treeitem");
    element.setAttribute("aria-level", String(row.depth + 1));
    element.className = ROW;
    element.style.paddingLeft = `${4 + row.depth * INDENT}px`;
    let fold: HTMLButtonElement | null = null;
    if (row.foldable) {
      fold = document.createElement("button");
      fold.type = "button";
      fold.dataset.fold = "";
      fold.className = `grid size-4 shrink-0 place-items-center rounded text-zinc-400 hover:text-zinc-700 ${FOCUS}`;
      const icon = this.icon();
      if (icon) fold.append(icon);
      element.append(fold);
    } else if (row.kind !== "more") {
      const gap = document.createElement("span");
      gap.className = "w-4 shrink-0";
      gap.setAttribute("aria-hidden", "true");
      element.append(gap);
    }
    const label = document.createElement("span");
    label.className = "shrink-0 text-zinc-500";
    label.dataset.label = "";
    const value = document.createElement(
      row.kind === "more" ? "button" : "span",
    );
    if (row.kind === "more") {
      (value as HTMLButtonElement).type = "button";
      value.dataset.more = "";
      value.className = `ml-4 rounded px-1 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${FOCUS}`;
    } else {
      value.className = `min-w-0 ${VALUE_LOOK[row.kind] ?? "text-zinc-900"}`;
      value.dataset.value = "";
    }
    element.append(label, value);
    const parts: RowParts = {
      row: element,
      fold,
      label,
      value,
      kind: row.kind,
      shown: "",
      open: null,
    };
    this.parts.set(row.key, parts);
    return parts;
  }

  private write(parts: RowParts, row: TreeRow): void {
    const shown = `${row.label}\u0000${row.value}`;
    if (shown !== parts.shown) {
      parts.shown = shown;
      parts.label.textContent = row.label;
      parts.value.textContent = row.value;
    }
    if (parts.fold && parts.open !== row.open) {
      parts.open = row.open;
      parts.row.setAttribute("aria-expanded", String(row.open));
      parts.fold.setAttribute(
        "aria-label",
        `${row.open ? "Fold" : "Unfold"} ${row.label}`,
      );
      parts.fold.firstElementChild?.classList.toggle("rotate-90", row.open);
    }
  }

  private readonly click = (event: Event) => {
    const target = event.target as Element | null;
    const element = target?.closest<HTMLElement>("[data-key]");
    if (!element || !this.message) return;
    const key = element.dataset.key ?? "";
    if (target?.closest("[data-more]")) {
      const row = rowsOf(this.message, this.state).find((r) => r.key === key);
      if (!row) return;
      const array = arrayOfMore(row);
      this.state = showMore(this.state, array, shownOf(this.message, array));
      this.onState(this.state);
      return;
    }
    if (element.dataset.kind && this.parts.get(key)?.fold) {
      this.state = toggle(this.state, key);
      this.draw();
    }
  };
}
