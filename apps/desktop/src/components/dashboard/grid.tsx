"use client";

import { clsx } from "clsx";
import {
  type ReactNode,
  type Ref,
  useCallback,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import { type Aim, aimAt, type TabExtent } from "@/lib/dashboard/landing";
import {
  activate as activateIn,
  changePanel,
  type DividerPlace,
  dragDivider,
  evenSizes,
  findPanel,
  type Landing,
  landMoved,
  landPanel,
  movePanel as movePanelIn,
  type Node,
  neighbour as neighbourOf,
  nodeAt,
  normalised,
  type Panel,
  type Placed,
  panelsOf,
  pathKey,
  place,
  type Rect,
  type Room,
  type StackPlace,
  setSizes,
  type Way,
  type Zone,
} from "@/lib/dashboard/layout";
import {
  KIND_TITLES,
  panelHeading,
  panelTitle,
  panelTooltip,
} from "@/lib/dashboard/panels";
import { GearSettingIcon } from "../icons/bulk/gear-setting";
import { MinimizeIcon } from "../icons/bulk/minimize";
import { MoreIcon } from "../icons/bulk/more";
import { PencilIcon } from "../icons/bulk/pencil";
import { XIcon } from "../icons/bulk/x";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "../ui/dropdown-menu";
import { FLOATING, FOCUS, ICON_BUTTON } from "../ui/styles";
import { fadeIn, reducedMotion, slideBar, slideBox } from "./slide";

/** Room each stack's tab bar takes, and each divider. */
export const ROOM: Room = { tabBar: 32, divider: 1, pageBar: 32 };

/** Least room a stack keeps along a split: across a row, and down a column. */
const LEAST_PX = { row: 160, column: 96 };

/** How far the pointer must move before a press on a tab becomes a drag. */
const DRAG_THRESHOLD = 4;

/**
 * How soon after a pointer changed the arrangement the new one must arrive to slide to
 * it; a change from anywhere else later (an agent, an undo) appears at once.
 */
const SLIDE_WITHIN_MS = 600;

/** Where the drag preview sits from the pointer, and how near the window's edge it may go. */
const PREVIEW_OFFSET = { x: 14, y: 18 };
const PREVIEW_MARGIN = 8;

/** A new panel dragged onto the grid from outside it, such as from "Add panel". */
export interface NewPanelDrag {
  title: string;
  /** Its type's name, shown beside the title when the two differ. */
  type: string;
  /** Makes the panel, with an id the dashboard does not hold yet. */
  make: () => Panel;
  /** Called once the press has become a drag, so the menu it came from can close. */
  onStart?: () => void;
  /**
   * What dropping it on the middle of `target` makes of that panel instead of adding a
   * new one, with the words for it (`"Add to Plot"`), or null where it goes in as a new
   * tab. A topic dragged onto a Plot adds a series this way.
   */
  onto?: (target: Panel) => { panel: Panel; action: string } | null;
}

/** What the dashboard around the grid can ask of it. */
export interface GridHandle {
  /**
   * Follows a press outside the grid, such as on a menu item: once it moves it is a drag
   * of a new panel onto the grid; let go first, it stays a click.
   */
  dragNew(event: PointerEvent, item: NewPanelDrag): void;
  /** Slides the panels to their places at the next change of the arrangement. */
  slideNext(): void;
}

/** What is being dragged: a panel on the dashboard, or a new one. */
type DragSource =
  | { kind: "move"; panel: Panel }
  | { kind: "new"; item: NewPanelDrag };

/** The name of a panel's type, as the drag preview shows it beside its title. */
const typeTitle = (panel: Panel) =>
  panel.kind === "panel" ? panelTitle(panel) : KIND_TITLES[panel.kind];

/** What the drop outline says it is, for whoever reads the page. */
const zoneName = (landing: Landing) =>
  landing.kind === "zone"
    ? landing.zone
    : landing.kind === "edge"
      ? `edge-${landing.edge}`
      : landing.kind;

/** What letting go of a dragged panel does there, as the card beside the pointer says it. */
function actionOf(landing: Landing): string {
  switch (landing.kind) {
    case "zone":
      return ZONE_ACTIONS[landing.zone];
    case "strip":
      return "Stack as tab";
    case "edge":
      return `Along the ${landing.edge} edge`;
    case "page":
      return "Into this tab";
    case "whole":
      return "";
  }
}

const ZONE_ACTIONS: Record<Zone, string> = {
  left: "Split left",
  right: "Split right",
  top: "Split above",
  bottom: "Split below",
  center: "Stack as tab",
};

/**
 * Takes the click a drag from outside the grid ends in, so the row it started on, such
 * as a topic's, does not also take it as a press.
 */
function swallowClick() {
  const swallow = (event: MouseEvent) => {
    event.stopPropagation();
    event.preventDefault();
  };
  window.addEventListener("click", swallow, { capture: true, once: true });
  // A drop with no click after it leaves nothing waiting.
  setTimeout(() => window.removeEventListener("click", swallow, true), 0);
}

/** How far an arrow key moves a divider, as a share of its split; Shift moves more. */
const KEY_STEP = 0.02;
const KEY_STEP_SHIFT = 0.1;

const dividerKey = (d: Pick<DividerPlace, "path" | "index">) =>
  `${pathKey(d.path)}|${d.index}`;

const position = (rect: Rect): React.CSSProperties => ({
  left: rect.x,
  top: rect.y,
  width: rect.width,
  height: rect.height,
});

/** Writes `rect` straight into an element's style, as a drag does between renders. */
function placeElement(element: HTMLElement | undefined, rect: Rect) {
  if (!element) return;
  element.style.left = `${rect.x}px`;
  element.style.top = `${rect.y}px`;
  element.style.width = `${rect.width}px`;
  element.style.height = `${rect.height}px`;
}

interface Props {
  layout: Node | null;
  /** Puts a new tree in place, as a drop, a close or a resize makes it. */
  onLayout: (next: Node | null) => void;
  /** The panel the keyboard is in. */
  focused: string | null;
  onFocus: (id: string) => void;
  /** The panel filling the page, if one does. */
  maximised: string | null;
  onMaximise: (id: string | null) => void;
  /** Where everything was last placed, for the page to add a panel beside another. */
  placedRef: React.RefObject<Placed | null>;
  /** What a panel shows. Called for every panel, shown or in a hidden tab. */
  renderPanel: (panel: Panel) => ReactNode;
  /** Whether a panel's body lets the canvas behind it show through, as a plot's does. */
  clear: (panel: Panel) => boolean;
  /** Opens what a panel shows for changing, from its pencil. */
  onEdit: (panel: Panel) => void;
  /** Whether a panel has anything to change. */
  editable: (panel: Panel) => boolean;
  onClose: (id: string) => void;
  /** Opens the "Add panel" menu to add one beside `panel`, from `anchor`. */
  onAddBeside?: (panel: Panel, anchor: Element, fromKeys: boolean) => void;
  /** Opens a panel's settings. */
  onSettings?: (panel: Panel) => void;
  /** Whether a panel has settings to open. */
  hasSettings?: (panel: Panel) => boolean;
  /** Puts a copy of a panel beside it, as Foxglove's Split right and Split down. */
  onSplit?: (panel: Panel, zone: "right" | "bottom") => void;
  /** Drawn behind the panels, the full size of the grid, such as the plots' canvas. */
  behind?: ReactNode;
  /** Shown with no panels. */
  empty: ReactNode;
  mac: boolean;
  /** For the dashboard around it: dragging new panels in, and sliding to a change. */
  gridHandle?: Ref<GridHandle>;
}

/**
 * The panels of a dashboard, tiled with no gaps: stacks of tabs with hairlines between
 * them. Drag a hairline to resize the two either side, or double-click it to share
 * their room evenly. Drag a panel by its title bar, as React Mosaic's: a card with its
 * name follows the pointer while the panel left behind dims, and an outline shows the
 * area it will take: half of another panel by its edge, the whole of it by its middle
 * (as a tab), a column or row along the dashboard's own edge, or a place between two
 * tabs. Escape, or letting go where nothing is outlined, changes nothing. New panels
 * are dragged in from the "Add panel" menu the same way (`GridHandle.dragNew`).
 *
 * Where everything sits is worked out from the tree (`place`), never measured, and
 * each panel is one element kept for as long as the panel lives, wherever the tree
 * puts it, so a Scene or a camera is never started again by a rearrangement. While a
 * hairline is dragged its new place is written straight into the styles, once a frame,
 * and React hears of it only when it is let go of; a dragged panel's card and outline
 * are written the same way, and React hears of the drag only at the drop. When a drop,
 * a click on Close or on a divider changes the arrangement, the panels slide to their
 * new places by transforms alone (FLIP); never after a key, and never for someone who
 * asks for less motion.
 *
 * Keys, wherever the keyboard is but in a text field: Alt+arrow goes to the panel that
 * way; Alt+Shift+arrow moves the panel into the stack that way, or out of its own
 * stack to that side when there is none; Cmd+Shift+Enter (Ctrl+Shift+Enter) fills the
 * page with the panel and back. A focused hairline moves with the arrows and evens out
 * with Enter.
 */
export function DashboardGrid({
  layout,
  onLayout,
  focused,
  onFocus,
  maximised,
  onMaximise,
  placedRef,
  renderPanel,
  clear,
  onEdit,
  editable,
  onClose,
  onAddBeside,
  onSettings,
  hasSettings,
  onSplit,
  behind,
  empty,
  mac,
  gridHandle,
}: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const stackEls = useRef(new Map<string, HTMLElement>());
  const panelEls = useRef(new Map<string, HTMLElement>());
  const dividerEls = useRef(new Map<string, HTMLElement>());
  const overlayRef = useRef<HTMLDivElement>(null);
  const caretRef = useRef<HTMLDivElement>(null);
  const previewRef = useRef<HTMLDivElement>(null);
  const previewTitleRef = useRef<HTMLSpanElement>(null);
  const previewTypeRef = useRef<HTMLSpanElement>(null);
  const shieldRef = useRef<HTMLDivElement>(null);
  // The preview floats above everything, outside any transformed ancestor.
  const [portal, setPortal] = useState<HTMLElement | null>(null);
  useEffect(() => setPortal(document.body), []);
  /** When a pointer last changed the arrangement, for the change to slide. */
  const slideAt = useRef(Number.NEGATIVE_INFINITY);
  const slideNext = useCallback(() => {
    slideAt.current = performance.now();
  }, []);
  /** The tree as a hairline being dragged has it, ahead of React. */
  const draggedRef = useRef<Node | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);

  useLayoutEffect(() => {
    const container = containerRef.current;
    if (!container) return;
    const measure = () =>
      setSize((now) =>
        now.width === container.clientWidth &&
        now.height === container.clientHeight
          ? now
          : { width: container.clientWidth, height: container.clientHeight },
      );
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(container);
    return () => observer.disconnect();
  }, []);

  const box = useMemo(
    () => ({ x: 0, y: 0, width: size.width, height: size.height }),
    [size],
  );
  const settled = useMemo(
    () => place(layout, box, ROOM, maximised),
    [layout, box, maximised],
  );
  // A render while a hairline is dragged keeps it where the drag has it.
  const placed = draggedRef.current
    ? place(draggedRef.current, box, ROOM, maximised)
    : settled;
  placedRef.current = placed;
  const layoutRef = useRef(layout);
  layoutRef.current = layout;
  const placedNow = useRef(placed);
  placedNow.current = placed;
  const boxNow = useRef(box);
  boxNow.current = box;
  const maximisedNow = useRef(maximised);
  maximisedNow.current = maximised;

  // ── Sliding to a new arrangement ────────────────────────────────────────────────
  /** Where everything was at the last render, for a change to slide from. */
  const placedBefore = useRef<Placed | null>(null);
  useLayoutEffect(() => {
    const before = placedBefore.current;
    placedBefore.current = placed;
    if (!before || before === placed) return;
    if (performance.now() - slideAt.current > SLIDE_WITHIN_MS) return;
    slideAt.current = Number.NEGATIVE_INFINITY;
    if (reducedMotion()) return;
    // Each panel from where it was shown; one that was not shown fades in.
    for (const [id, rect] of placed.panels) {
      const element = panelEls.current.get(id);
      const old = before.panels.get(id);
      if (!element) continue;
      if (old) slideBox(element, old, rect);
      else fadeIn(element);
    }
    // A stack's element is kept by its place in the tree, which may now be another
    // stack's, so each stack slides from the stack before most like it.
    for (const stack of placed.stacks) {
      const element = stackEls.current.get(pathKey(stack.path));
      if (!element) continue;
      const old = likest(stack, before.stacks);
      if (old) slideBar(element, old.rect, stack.rect);
      else fadeIn(element);
    }
    // Hairlines that moved come back once the panels have.
    const lines = new Map(before.dividers.map((d) => [dividerKey(d), d.rect]));
    for (const divider of placed.dividers) {
      const key = dividerKey(divider);
      const old = lines.get(key);
      const element = dividerEls.current.get(key);
      if (element && !(old && sameRect(old, divider.rect))) fadeIn(element);
    }
  }, [placed]);

  /** Puts every stack, panel and hairline where `next` places them, outside React. */
  const writePlaced = useCallback((next: Placed) => {
    for (const stack of next.stacks)
      placeElement(stackEls.current.get(pathKey(stack.path)), stack.rect);
    for (const [id, rect] of next.panels)
      placeElement(panelEls.current.get(id), rect);
    for (const divider of next.dividers)
      placeElement(dividerEls.current.get(dividerKey(divider)), divider.rect);
  }, []);

  // ── Dragging a hairline ─────────────────────────────────────────────────────────
  const startDivider = (
    event: React.PointerEvent<HTMLElement>,
    divider: DividerPlace,
  ) => {
    const tree = layoutRef.current;
    const split = tree ? nodeAt(tree, divider.path) : undefined;
    if (event.button !== 0 || !tree || split?.kind !== "split") return;
    event.preventDefault();
    const element = event.currentTarget;
    element.setPointerCapture(event.pointerId);
    const across = divider.direction === "row";
    const length = across ? divider.span.width : divider.span.height;
    const least = LEAST_PX[divider.direction] / Math.max(length, 1);
    const start = across ? event.clientX : event.clientY;
    const sizes = normalised(split.sizes);
    let frame = 0;
    let latest = tree;
    setDragging("divider");
    const move = (moved: PointerEvent) => {
      const by =
        ((across ? moved.clientX : moved.clientY) - start) /
        Math.max(length, 1);
      latest = setSizes(
        tree,
        divider.path,
        dragDivider(sizes, divider.index, by, least),
      );
      draggedRef.current = latest;
      // One write a frame, however often the pointer moves.
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        writePlaced(place(latest, box, ROOM, maximised));
      });
    };
    const end = () => {
      cancelAnimationFrame(frame);
      element.removeEventListener("pointermove", move);
      element.removeEventListener("pointerup", end);
      element.removeEventListener("pointercancel", end);
      draggedRef.current = null;
      setDragging(null);
      if (latest !== tree) onLayout(latest);
    };
    element.addEventListener("pointermove", move);
    element.addEventListener("pointerup", end);
    element.addEventListener("pointercancel", end);
  };

  const keyDivider = (
    event: React.KeyboardEvent<HTMLElement>,
    divider: DividerPlace,
  ) => {
    const tree = layoutRef.current;
    const split = tree ? nodeAt(tree, divider.path) : undefined;
    if (!tree || split?.kind !== "split") return;
    if (event.key === "Enter") {
      event.preventDefault();
      onLayout(evenSizes(tree, divider.path));
      return;
    }
    const back = divider.direction === "row" ? "ArrowLeft" : "ArrowUp";
    const on = divider.direction === "row" ? "ArrowRight" : "ArrowDown";
    if (event.key !== back && event.key !== on) return;
    event.preventDefault();
    const step = event.shiftKey ? KEY_STEP_SHIFT : KEY_STEP;
    const length =
      divider.direction === "row" ? divider.span.width : divider.span.height;
    const least = LEAST_PX[divider.direction] / Math.max(length, 1);
    onLayout(
      setSizes(
        tree,
        divider.path,
        dragDivider(
          normalised(split.sizes),
          divider.index,
          event.key === on ? step : -step,
          least,
        ),
      ),
    );
  };

  // ── Dragging a panel ────────────────────────────────────────────────────────────
  /**
   * Follows a press: once the pointer has moved a few pixels it is a drag of `source`,
   * shown by a card at the pointer and an outline of where it would land, both written
   * straight into the page; before that, letting go is a press (`onPress`). Listened
   * for on the window, so a press on a menu that closes as the drag starts goes on.
   */
  const startDrag = (
    start: PointerEvent,
    source: DragSource,
    capture: HTMLElement | null,
    onPress?: () => void,
  ) => {
    const container = containerRef.current;
    const overlay = overlayRef.current;
    const caret = caretRef.current;
    const preview = previewRef.current;
    const shield = shieldRef.current;
    if (
      start.button !== 0 ||
      !container ||
      !overlay ||
      !caret ||
      !preview ||
      !shield
    )
      return;
    const pointer = start.pointerId;
    const from = { x: start.clientX, y: start.clientY };
    const movingId = source.kind === "move" ? source.panel.id : null;
    const still = reducedMotion();
    let moving = false;
    let bounds = container.getBoundingClientRect();
    let size = { width: 0, height: 0 };
    /** A new panel as it would be made now, to ask where it could go. */
    let fresh: Panel | null = null;
    let aimKey: string | null = null;
    let aim: Aim | null = null;
    /** A panel a new one is dropped into, as it would become (`NewPanelDrag.onto`). */
    let into: { target: string; panel: Panel } | null = null;
    /** What the card beside the pointer says when nothing is aimed at. */
    let restingType = "";
    const tabs = new Map<string, TabExtent[]>();
    const dimmed: HTMLElement[] = [];

    /** Where a stack's tabs run, read from the page once a drag. */
    const tabsOf = (stack: StackPlace): TabExtent[] => {
      const key = pathKey(stack.path);
      let found = tabs.get(key);
      if (!found) {
        const element = stackEls.current.get(key);
        found = element
          ? [...element.querySelectorAll<HTMLElement>('[role="tab"]')].map(
              (tab) => {
                const rect = tab.getBoundingClientRect();
                return {
                  left: rect.left - bounds.left,
                  right: rect.right - bounds.left,
                };
              },
            )
          : [];
        tabs.set(key, found);
      }
      return found;
    };

    /** Says on the card what letting go here does, measured again for its new width. */
    const sayAction = (action: string) => {
      const typeEl = previewTypeRef.current;
      if (!typeEl || typeEl.textContent === action) return;
      typeEl.textContent = action;
      typeEl.hidden = action === "";
      size = { width: preview.offsetWidth, height: preview.offsetHeight };
    };

    const hideAim = () => {
      aim = null;
      into = null;
      overlay.hidden = true;
      caret.hidden = true;
      sayAction(restingType);
    };

    /** Outlines where the panel would land, when it changes; never at every move. */
    const aimFor = (at: { x: number; y: number }) => {
      const found = aimAt(placedNow.current, at, boxNow.current, {
        empty: layoutRef.current === null,
        edges: maximisedNow.current === null,
        divider: ROOM.divider,
        tabBar: ROOM.tabBar,
        tabs: tabsOf,
      });
      const key = found ? JSON.stringify(found.landing) : "";
      if (key === aimKey) return;
      aimKey = key;
      if (!found) return hideAim();
      const tree = layoutRef.current;
      // The middle of a panel that can take what is dragged takes it into itself.
      const onto = source.kind === "new" ? source.item.onto : undefined;
      if (
        onto &&
        found.landing.kind === "zone" &&
        found.landing.zone === "center"
      ) {
        const target = findPanel(tree, found.landing.target);
        const made = target ? onto(target) : null;
        const rect = target && placedNow.current.panels.get(target.id);
        if (target && made && rect) {
          overlay.hidden = false;
          overlay.dataset.zone = "into";
          overlay.dataset.target = target.id;
          placeElement(overlay, rect);
          caret.hidden = true;
          aim = found;
          into = { target: target.id, panel: made.panel };
          sayAction(made.action);
          return;
        }
      }
      into = null;
      const id = movingId ?? fresh?.id;
      const next = movingId
        ? landMoved(tree, movingId, found.landing)
        : fresh
          ? landPanel(tree, fresh, found.landing)
          : tree;
      // Nowhere to go, or no change: nothing is outlined, and letting go does nothing.
      if (next === tree || !id) return hideAim();
      const outline =
        found.outline ??
        place(next, boxNow.current, ROOM).stacks.find((stack) =>
          stack.panels.some((panel) => panel.id === id),
        )?.rect;
      if (!outline) return hideAim();
      // It jumps from one target to the next, as exact as the pointer.
      overlay.hidden = false;
      overlay.dataset.zone = zoneName(found.landing);
      overlay.dataset.target =
        "target" in found.landing ? found.landing.target : "";
      placeElement(overlay, outline);
      caret.hidden = !found.caret;
      if (found.caret) placeElement(caret, found.caret);
      aim = found;
      // A panel made from a topic says which panel it will be, then where.
      const action = actionOf(found.landing);
      sayAction(
        !action
          ? restingType
          : onto && restingType
            ? `${restingType} · ${action.toLowerCase()}`
            : action,
      );
    };

    /** Puts the card just off the pointer, on the side with room for it. */
    const placePreview = (x: number, y: number) => {
      const left =
        x + PREVIEW_OFFSET.x + size.width > window.innerWidth - PREVIEW_MARGIN
          ? x - PREVIEW_OFFSET.x - size.width
          : x + PREVIEW_OFFSET.x;
      const top =
        y + PREVIEW_OFFSET.y + size.height > window.innerHeight - PREVIEW_MARGIN
          ? y - PREVIEW_OFFSET.x - size.height
          : y + PREVIEW_OFFSET.y;
      preview.style.translate = `${Math.round(left)}px ${Math.round(top)}px`;
    };

    const begin = () => {
      moving = true;
      bounds = container.getBoundingClientRect();
      if (source.kind === "new") {
        source.item.onStart?.();
        fresh = source.item.make();
        // A press on text, such as a field's name, may have begun selecting it.
        window.getSelection()?.removeAllRanges();
      }
      const holder = capture ?? container;
      try {
        holder.setPointerCapture(pointer);
      } catch {
        // The pointer is already gone; the window still hears it let go.
      }
      // The grabbing hand wherever the pointer goes, and nothing under it hovered or
      // selected: one element shown, not a rule that restyles the whole page.
      shield.hidden = false;
      holder.style.cursor = "grabbing";
      container.dataset.dragging = movingId ?? "new";
      if (movingId) {
        const section = panelEls.current.get(movingId);
        if (section) dimmed.push(section);
        dimmed.push(
          ...container.querySelectorAll<HTMLElement>(
            `[role="tab"][data-panel-id="${CSS.escape(movingId)}"]`,
          ),
        );
        for (const element of dimmed) element.dataset.dragSource = "";
      }
      const title =
        source.kind === "move" ? panelTitle(source.panel) : source.item.title;
      const type =
        source.kind === "move" ? typeTitle(source.panel) : source.item.type;
      if (previewTitleRef.current) previewTitleRef.current.textContent = title;
      restingType = type === title ? "" : type;
      if (previewTypeRef.current) {
        previewTypeRef.current.textContent = restingType;
        previewTypeRef.current.hidden = restingType === "";
      }
      preview.hidden = false;
      size = { width: preview.offsetWidth, height: preview.offsetHeight };
      if (!still)
        preview.animate(
          [
            { opacity: 0, transform: "scale(0.96)" },
            { opacity: 1, transform: "none" },
          ],
          { duration: 120, easing: "cubic-bezier(0.23, 1, 0.32, 1)" },
        );
    };

    const move = (event: PointerEvent) => {
      if (event.pointerId !== pointer) return;
      if (!moving) {
        if (
          Math.hypot(event.clientX - from.x, event.clientY - from.y) <
          DRAG_THRESHOLD
        )
          return;
        begin();
      }
      placePreview(event.clientX, event.clientY);
      aimFor({ x: event.clientX - bounds.left, y: event.clientY - bounds.top });
    };

    const finish = (drop: boolean) => {
      window.removeEventListener("pointermove", move, true);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", cancel, true);
      window.removeEventListener("keydown", onEscape, true);
      window.removeEventListener("blur", cancel);
      if (!moving) {
        onPress?.();
        return;
      }
      const landing = drop ? aim?.landing : undefined;
      const dropInto = drop ? into : null;
      hideAim();
      preview.hidden = true;
      shield.hidden = true;
      (capture ?? container).style.cursor = "";
      delete container.dataset.dragging;
      for (const element of dimmed) delete element.dataset.dragSource;
      if (!capture) swallowClick();
      const tree = layoutRef.current;
      if (dropInto) {
        const next = changePanel(tree, dropInto.target, () => dropInto.panel);
        if (next !== tree) onLayout(next);
        onFocus(dropInto.target);
        return;
      }
      if (!landing) return;
      const panel = source.kind === "move" ? source.panel : source.item.make();
      const next =
        source.kind === "move"
          ? landMoved(tree, panel.id, landing)
          : landPanel(tree, panel, landing);
      if (next === tree) return;
      slideNext();
      onLayout(next);
      onFocus(panel.id);
    };
    const up = (event: PointerEvent) => {
      if (event.pointerId === pointer) finish(true);
    };
    const cancel = () => finish(false);
    const onEscape = (key: KeyboardEvent) => {
      if (key.key !== "Escape" || !moving) return;
      key.preventDefault();
      key.stopPropagation();
      finish(false);
    };
    window.addEventListener("pointermove", move, true);
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", cancel, true);
    window.addEventListener("keydown", onEscape, true);
    window.addEventListener("blur", cancel);
  };
  const startDragNow = useRef(startDrag);
  startDragNow.current = startDrag;

  useImperativeHandle(
    gridHandle,
    () => ({
      dragNew: (event, item) =>
        startDragNow.current(event, { kind: "new", item }, null),
      slideNext,
    }),
    [slideNext],
  );

  /** A press on a panel's tab: shows it, or, once it moves, drags it. */
  const pressTab = (event: React.PointerEvent<HTMLElement>, panel: Panel) =>
    startDrag(
      event.nativeEvent,
      { kind: "move", panel },
      event.currentTarget,
      () => {
        onFocus(panel.id);
        const tree = layoutRef.current;
        if (tree) onLayout(activateIn(tree, panel.id));
      },
    );

  // ── Keys ────────────────────────────────────────────────────────────────────────
  const focusPanel = useCallback(
    (id: string) => {
      onFocus(id);
      // After React has shown it, in case it was in a hidden tab.
      requestAnimationFrame(() => {
        const element = panelEls.current.get(id);
        const into =
          element?.querySelector<HTMLElement>("[data-panel-focus]") ?? element;
        into?.focus({ preventScroll: true });
      });
    },
    [onFocus],
  );

  const keyRef = useRef<(event: KeyboardEvent) => void>(() => {});
  keyRef.current = (event: KeyboardEvent) => {
    if (event.defaultPrevented) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest("input, textarea, select, [contenteditable=true]"))
      return;
    const tree = layoutRef.current;
    if (!tree) return;
    const command = mac ? event.metaKey : event.ctrlKey;
    if (event.key === "Enter" && event.shiftKey && command && !event.altKey) {
      const id = focused ?? panelsOf(tree)[0]?.id ?? null;
      if (!id) return;
      event.preventDefault();
      onMaximise(maximised === id ? null : id);
      focusPanel(id);
      return;
    }
    const way = WAYS[event.key];
    if (!way || !event.altKey || event.metaKey || event.ctrlKey) return;
    event.preventDefault();
    const rects = placedNow.current.panels;
    const from = focused && rects.has(focused) ? focused : null;
    if (!from) {
      const first = [...rects.keys()][0];
      if (first) focusPanel(first);
      return;
    }
    const next = neighbourOf(rects, from, way);
    if (!event.shiftKey) {
      if (next) focusPanel(next);
      return;
    }
    // Into the stack that way, or out of its own stack to that side.
    if (maximised) onMaximise(null);
    const moved = next
      ? movePanelIn(tree, from, next, "center")
      : movePanelIn(tree, from, from, EDGE_OF[way]);
    if (moved !== tree) {
      onLayout(moved);
      focusPanel(from);
    }
  };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => keyRef.current(event);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  /**
   * Marks the stack of the panel under the pointer, so its header's icons show while the
   * pointer is over the panel's body as well as its tabs. Written on the element, so a
   * hover renders nothing.
   */
  const hoverStack = (id: string, on: boolean) => {
    const stack = placedNow.current.stacks.find(
      (s) => s.panels[s.active]?.id === id,
    );
    const element = stack && stackEls.current.get(pathKey(stack.path));
    if (!element) return;
    if (on) element.dataset.hover = "";
    else delete element.dataset.hover;
  };

  const allPanels = panelsOf(layout);
  const focusedStack = focused
    ? placed.stacks.find((s) => s.panels.some((p) => p.id === focused))
    : undefined;

  return (
    <div
      ref={containerRef}
      data-testid="dashboard-grid"
      data-dragging={dragging ?? undefined}
      className={clsx(
        "relative min-h-0 flex-1 overflow-hidden bg-white",
        dragging === "divider" && "select-none",
      )}
    >
      {behind}
      {layout === null && empty}

      {placed.stacks.map((stack) => {
        const key = pathKey(stack.path);
        const shown = stack.panels[stack.active];
        const isFocused = stack === focusedStack;
        return (
          <div
            key={key}
            ref={(element) => {
              if (element) stackEls.current.set(key, element);
              else stackEls.current.delete(key);
            }}
            data-testid="dashboard-stack"
            data-focused={isFocused || undefined}
            data-level={stack.level}
            className="group/stack pointer-events-none absolute"
            style={{ ...position(stack.rect), zIndex: 2 * stack.level + 1 }}
          >
            <div className="pointer-events-auto relative flex h-8 items-center bg-white pr-1">
              <div
                role="tablist"
                aria-label="Panels"
                className="relative isolate flex h-full min-w-0 flex-1 cursor-grab items-center overflow-x-auto [scrollbar-width:none] active:cursor-grabbing"
                // The bar beside the tabs drags the panel shown, as a title bar does.
                onPointerDown={(event) => {
                  if (event.target !== event.currentTarget || !shown) return;
                  event.preventDefault();
                  startDrag(
                    event.nativeEvent,
                    { kind: "move", panel: shown },
                    event.currentTarget,
                    () => onFocus(shown.id),
                  );
                }}
                onKeyDown={(event) => {
                  const step =
                    event.key === "ArrowRight"
                      ? 1
                      : event.key === "ArrowLeft"
                        ? -1
                        : 0;
                  if (!step || event.altKey) return;
                  event.preventDefault();
                  const index =
                    (stack.active + step + stack.panels.length) %
                    stack.panels.length;
                  const next = stack.panels[index];
                  const tree = layoutRef.current;
                  if (!next || !tree) return;
                  onLayout(activateIn(tree, next.id));
                  onFocus(next.id);
                  requestAnimationFrame(() =>
                    containerRef.current
                      ?.querySelector<HTMLElement>(
                        `[role=tab][data-panel-id="${CSS.escape(next.id)}"]`,
                      )
                      ?.focus(),
                  );
                }}
              >
                {/* The line under the tab shown, sliding to the next; one tab needs none. */}
                {stack.panels.length > 1 && (
                  <SlidingThumb
                    on={stack.panels[stack.active]?.id}
                    look="line"
                    inset={12}
                    className={isFocused ? "text-indigo-500" : "text-zinc-300"}
                  />
                )}
                {stack.panels.map((panel, index) => {
                  const active = index === stack.active;
                  return (
                    <button
                      key={panel.id}
                      type="button"
                      role="tab"
                      data-testid="dashboard-tab"
                      data-panel-id={panel.id}
                      aria-selected={active}
                      tabIndex={active ? 0 : -1}
                      title={`${panelTooltip(panel)}. Drag to move it.`}
                      onPointerDown={(event) => pressTab(event, panel)}
                      onDoubleClick={() =>
                        onMaximise(maximised === panel.id ? null : panel.id)
                      }
                      className={clsx(
                        // A grip: the grabbing hand, and a hairline under the title on hover.
                        "relative flex h-full max-w-80 min-w-16 cursor-grab overflow-hidden touch-none items-center px-3 text-[13px] whitespace-nowrap transition-opacity duration-150 ease-out after:pointer-events-none after:absolute after:inset-x-3 after:bottom-1.5 after:h-px after:bg-zinc-300 after:opacity-0 after:transition-opacity after:duration-150 hover:after:opacity-100 active:cursor-grabbing data-drag-source:opacity-40 data-drag-source:after:opacity-0! motion-reduce:transition-none",
                        // The tab shown keeps its words longest as the stack narrows.
                        active
                          ? isFocused
                            ? "shrink text-indigo-600"
                            : "shrink text-zinc-900"
                          : "shrink-[8] text-zinc-400 hover:text-zinc-700",
                        FOCUS,
                      )}
                    >
                      <Heading
                        panel={panel}
                        active={active}
                        // Crowded, a tab not shown says only what it shows.
                        brief={
                          !active &&
                          stack.rect.width / stack.panels.length < BRIEF_BELOW
                        }
                      />
                    </button>
                  );
                })}
              </div>
              {shown && (
                <div
                  data-testid="panel-toolbar"
                  className="flex h-8 shrink-0 items-center gap-0.5 pl-1"
                >
                  {editable(shown) && (
                    <button
                      type="button"
                      aria-label={`Change what ${panelTitle(shown)} shows`}
                      title="Change what it shows"
                      onClick={() => onEdit(shown)}
                      className={clsx(HEADER_ICON, onHover(isFocused))}
                    >
                      <PencilIcon className="size-3.5" />
                    </button>
                  )}
                  {onSettings && hasSettings?.(shown) && (
                    <button
                      type="button"
                      data-testid="panel-settings-open"
                      aria-label={`Settings of ${panelTitle(shown)}`}
                      aria-keyshortcuts=","
                      title="Settings (,)"
                      onClick={() => onSettings(shown)}
                      // With the panel's other icons, only while it is pointed at or
                      // holds the keyboard, so a dashboard at rest shows only its data
                      // (the owner's ask, 2026-12-09); "," opens it from the keyboard.
                      className={clsx(HEADER_ICON, onHover(isFocused))}
                    >
                      <GearSettingIcon className="size-3.5" />
                    </button>
                  )}
                  {maximised === shown.id && (
                    <button
                      type="button"
                      aria-label={`Restore ${panelTitle(shown)}`}
                      aria-pressed
                      aria-keyshortcuts={
                        mac ? "Meta+Shift+Enter" : "Control+Shift+Enter"
                      }
                      title={`Restore (${mac ? "⇧⌘↩" : "Ctrl+Shift+Enter"})`}
                      onClick={() => onMaximise(null)}
                      className={HEADER_ICON}
                    >
                      <MinimizeIcon className="size-3.5" />
                    </button>
                  )}
                  <PanelMoreMenu
                    title={panelTitle(shown)}
                    hidden={onHover(isFocused || maximised === shown.id)}
                    mac={mac}
                    maximised={maximised === shown.id}
                    onAddBeside={
                      onAddBeside
                        ? (anchor, fromKeys) =>
                            onAddBeside(shown, anchor, fromKeys)
                        : undefined
                    }
                    onSplit={
                      onSplit
                        ? (zone, pointer) => {
                            if (pointer) slideNext();
                            onSplit(shown, zone);
                          }
                        : undefined
                    }
                    onMaximise={() =>
                      onMaximise(maximised === shown.id ? null : shown.id)
                    }
                    onClose={(pointer) => {
                      if (pointer) slideNext();
                      onClose(shown.id);
                    }}
                  />
                  <button
                    type="button"
                    aria-label={`Close ${panelTitle(shown)}`}
                    title="Close"
                    onClick={(event) => {
                      // A click slides the rest into its room; Enter or Space does not.
                      if (event.detail > 0) slideNext();
                      onClose(shown.id);
                    }}
                    className={clsx(
                      HEADER_ICON,
                      onHover(isFocused || maximised === shown.id),
                    )}
                  >
                    <XIcon className="size-3.5" />
                  </button>
                </div>
              )}
            </div>
          </div>
        );
      })}

      {allPanels.map((panel) => {
        const rect = placed.panels.get(panel.id);
        return (
          <section
            key={panel.id}
            ref={(element) => {
              if (element) panelEls.current.set(panel.id, element);
              else panelEls.current.delete(panel.id);
            }}
            role="tabpanel"
            data-testid="dashboard-panel"
            data-panel-id={panel.id}
            data-kind={panel.kind}
            data-focused={panel.id === focused || undefined}
            aria-label={panelTooltip(panel)}
            tabIndex={-1}
            hidden={!rect}
            onPointerEnter={() => hoverStack(panel.id, true)}
            onPointerLeave={() => hoverStack(panel.id, false)}
            onPointerDownCapture={() => onFocus(panel.id)}
            onFocusCapture={() => onFocus(panel.id)}
            className={clsx(
              // Dims while it is dragged elsewhere.
              "absolute overflow-hidden outline-none transition-opacity duration-150 ease-out data-drag-source:opacity-40 motion-reduce:transition-none",
              !clear(panel) && "bg-white",
            )}
            style={
              rect
                ? {
                    ...position(rect),
                    zIndex: 2 * (placed.levels.get(panel.id) ?? 0),
                  }
                : undefined
            }
          >
            {renderPanel(panel)}
          </section>
        );
      })}

      {placed.dividers.map((divider) => {
        const key = dividerKey(divider);
        const tree = layout;
        const split = tree ? nodeAt(tree, divider.path) : undefined;
        const share =
          split?.kind === "split"
            ? Math.round(normalised(split.sizes)[divider.index] * 100)
            : 50;
        const across = divider.direction === "row";
        return (
          // biome-ignore lint/a11y/useSemanticElements: a window splitter is a focusable separator, which <hr> cannot be
          <div
            key={key}
            ref={(element) => {
              if (element) dividerEls.current.set(key, element);
              else dividerEls.current.delete(key);
            }}
            role="separator"
            data-testid="dashboard-divider"
            aria-orientation={across ? "vertical" : "horizontal"}
            aria-label="Resize the panels either side"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={share}
            aria-keyshortcuts={
              across
                ? "ArrowLeft ArrowRight Shift+ArrowLeft Shift+ArrowRight Enter"
                : "ArrowUp ArrowDown Shift+ArrowUp Shift+ArrowDown Enter"
            }
            title="Drag to resize; double-click to share evenly"
            tabIndex={0}
            onPointerDown={(event) => startDivider(event, divider)}
            onDoubleClick={() => {
              const now = layoutRef.current;
              if (!now) return;
              slideNext();
              onLayout(evenSizes(now, divider.path));
            }}
            onKeyDown={(event) => keyDivider(event, divider)}
            className={clsx(
              "group/divider absolute touch-none bg-zinc-100 outline-none hover:bg-zinc-300 focus-visible:bg-indigo-400",
              across ? "cursor-col-resize" : "cursor-row-resize",
            )}
            style={{
              ...position(divider.rect),
              zIndex: 10 + 2 * divider.level,
            }}
          >
            {/* Takes the pointer a little either side of the hairline. */}
            <span
              aria-hidden
              className={clsx(
                "absolute",
                across ? "-inset-x-1 inset-y-0" : "-inset-y-1 inset-x-0",
              )}
            />
          </div>
        );
      })}

      {/* Where a dragged panel would land: exactly the area it will take. */}
      <div
        ref={overlayRef}
        data-testid="dashboard-drop"
        hidden
        aria-hidden
        className="pointer-events-none absolute z-40 bg-indigo-500/10 shadow-[inset_0_0_0_1px_rgba(99,102,241,0.6)]"
      />
      {/* Between two tabs: the line where it will stand. */}
      <div
        ref={caretRef}
        data-testid="dashboard-drop-caret"
        hidden
        aria-hidden
        className="pointer-events-none absolute z-50 rounded-full bg-indigo-500"
      />
      {portal &&
        createPortal(
          <div
            ref={shieldRef}
            data-testid="dashboard-drag-shield"
            hidden
            aria-hidden
            className="fixed inset-0 z-[99] cursor-grabbing select-none"
          />,
          portal,
        )}
      {portal &&
        createPortal(
          <div
            ref={previewRef}
            data-testid="dashboard-drag-preview"
            hidden
            aria-hidden
            className={`pointer-events-none fixed top-0 left-0 z-[100] flex h-8 max-w-72 origin-top-left items-center will-change-[translate] gap-1.5 rounded-full bg-white px-3 text-[13px] tracking-tight whitespace-nowrap ${FLOATING}`}
          >
            <span ref={previewTitleRef} className="truncate text-zinc-900" />
            <span ref={previewTypeRef} className="shrink-0 text-zinc-400" />
          </div>,
          portal,
        )}
    </div>
  );
}

const sameRect = (a: Rect, b: Rect) =>
  a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;

/**
 * Of the stacks before a change, the one `stack` grew from: the one sharing most of its
 * panels for its size, and of those alike, the nearest. A panel dropped alone in a new
 * stack takes its bar from where it came; a stack that gained a tab keeps its own.
 */
function likest(
  stack: StackPlace,
  before: readonly StackPlace[],
): StackPlace | undefined {
  const ids = new Set(stack.panels.map((panel) => panel.id));
  let best: StackPlace | undefined;
  let bestScore: [number, number] = [0, 0];
  for (const old of before) {
    const shared = old.panels.filter((panel) => ids.has(panel.id)).length;
    if (shared === 0) continue;
    const alike = shared / (ids.size + old.panels.length - shared);
    const near = -Math.hypot(
      old.rect.x - stack.rect.x,
      old.rect.y - stack.rect.y,
    );
    if (
      !best ||
      alike > bestScore[0] ||
      (alike === bestScore[0] && near > bestScore[1])
    ) {
      best = old;
      bestScore = [alike, near];
    }
  }
  return best;
}

const WAYS: Record<string, Way | undefined> = {
  ArrowLeft: "left",
  ArrowRight: "right",
  ArrowUp: "up",
  ArrowDown: "down",
};

const EDGE_OF: Record<Way, Exclude<Zone, "center">> = {
  left: "left",
  right: "right",
  up: "top",
  down: "bottom",
};

/** The panel header's icons: zinc-500, a step darker than the app's quiet icons. */
const HEADER_ICON = ICON_BUTTON.replace("text-zinc-400", "text-zinc-500");

/**
 * Shown while the stack is hovered or holds the keyboard, else invisible but keeping its
 * room, so the tabs never run under the icons.
 */
const onHover = (always: boolean) =>
  always
    ? undefined
    : "pointer-events-none opacity-0 group-focus-within/stack:pointer-events-auto group-focus-within/stack:opacity-100 group-hover/stack:pointer-events-auto group-hover/stack:opacity-100 group-data-hover/stack:pointer-events-auto group-data-hover/stack:opacity-100";

/**
 * A panel's ⋮ menu: add a panel beside it, Foxglove's Split right and Split down (a copy
 * with its settings), fill the page, close.
 */
function PanelMoreMenu({
  title,
  hidden,
  mac,
  maximised,
  onAddBeside,
  onSplit,
  onMaximise,
  onClose,
}: {
  title: string;
  /** Classes that hide it until the stack is hovered. */
  hidden: string | undefined;
  mac: boolean;
  maximised: boolean;
  onAddBeside?: (anchor: Element, fromKeys: boolean) => void;
  /** `pointer`: chosen by a click, not a key. */
  onSplit?: (zone: "right" | "bottom", pointer: boolean) => void;
  onMaximise: () => void;
  onClose: (pointer: boolean) => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        ref={trigger}
        data-testid="panel-more"
        aria-label={`More for ${title}`}
        title="More"
        className={clsx(HEADER_ICON, hidden)}
      >
        <MoreIcon className="size-3.5" />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="min-w-52">
        {onAddBeside && (
          <DropdownMenuItem
            data-testid="panel-add-beside"
            onClick={(event) => {
              const anchor = trigger.current;
              const fromKeys = event.detail === 0;
              // Once this menu has gone, so the panel menu takes the keyboard.
              if (anchor)
                requestAnimationFrame(() => onAddBeside(anchor, fromKeys));
            }}
          >
            Add panel beside
          </DropdownMenuItem>
        )}
        {onSplit && (
          <>
            <DropdownMenuItem
              data-testid="panel-split-right"
              onClick={(event) => onSplit("right", event.detail > 0)}
            >
              Split right
            </DropdownMenuItem>
            <DropdownMenuItem
              data-testid="panel-split-down"
              onClick={(event) => onSplit("bottom", event.detail > 0)}
            >
              Split down
            </DropdownMenuItem>
          </>
        )}
        <DropdownMenuSeparator />
        <DropdownMenuItem data-testid="panel-maximise" onClick={onMaximise}>
          {maximised ? "Restore" : "Fill the page"}
          <DropdownMenuShortcut>
            {mac ? "⇧⌘↩" : "Ctrl+Shift+Enter"}
          </DropdownMenuShortcut>
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          data-testid="panel-close"
          onClick={(event) => onClose(event.detail > 0)}
        >
          Close
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** Narrower than this a tab, a tab not shown drops its panel's name. */
const BRIEF_BELOW = 200;

/** Keeps a path's end in view as it is cut short from its start: `…/camera/rgb`. */
const LRM = "\u200e";

/**
 * A tab's title: the panel's name, quiet beside what it shows, and what it shows in the
 * tab's own colour, cut short from its start so the end of a long path stays.
 */
function Heading({
  panel,
  active,
  brief,
}: {
  panel: Panel;
  active: boolean;
  /** Only what it shows, without its name. */
  brief: boolean;
}) {
  const { name, shows } = panelHeading(panel);
  if (!shows) return <span className="truncate">{name}</span>;
  if (brief)
    return (
      <span className="min-w-0 truncate [direction:rtl]">
        {LRM}
        {shows}
        {LRM}
      </span>
    );
  return (
    <span className="flex min-w-0 items-baseline">
      {/* The name gives way first: what it shows is what tells two panels apart. */}
      <span
        className={clsx(
          "max-w-fit min-w-6 shrink-[100] truncate",
          active && "text-zinc-400",
        )}
      >
        {name}
      </span>
      <span
        aria-hidden
        className={clsx("shrink-0 px-1", active && "text-zinc-300")}
      >
        ·
      </span>
      <span className="min-w-0 truncate [direction:rtl]">
        {LRM}
        {shows}
        {LRM}
      </span>
    </span>
  );
}
