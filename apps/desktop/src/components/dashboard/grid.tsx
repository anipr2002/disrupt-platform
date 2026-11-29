"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import {
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  activate as activateIn,
  type DividerPlace,
  dragDivider,
  dropZone,
  emptyPageAt,
  evenSizes,
  movePanel as movePanelIn,
  movePanelToPage,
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
  setSizes,
  stackAt,
  type Way,
  type Zone,
  zoneRect,
} from "@/lib/dashboard/layout";
import { panelTitle, panelTooltip } from "@/lib/dashboard/panels";
import {
  GearSettingIcon,
  MaximizeIcon,
  MinimizeIcon,
  MoreIcon,
  PencilIcon,
  PlusIcon,
  XIcon,
} from "../icons/bulk.generated";
import { FLOATING, FOCUS, ICON_BUTTON } from "../ui/styles";

/** Room each stack's tab bar takes, and each divider. */
export const ROOM: Room = { tabBar: 32, divider: 1, pageBar: 32 };

/** Least room a stack keeps along a split: across a row, and down a column. */
const LEAST_PX = { row: 160, column: 96 };

/** How far the pointer must move before a press on a tab becomes a drag. */
const DRAG_THRESHOLD = 4;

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
}

/**
 * The panels of a dashboard, tiled with no gaps: stacks of tabs with hairlines between
 * them. Drag a hairline to resize the two either side, or double-click it to share
 * their room evenly; drag a tab onto another stack's edge to split there, or onto its
 * middle to stack it as a tab.
 *
 * Where everything sits is worked out from the tree (`place`), never measured, and
 * each panel is one element kept for as long as the panel lives, wherever the tree
 * puts it, so a Scene or a camera is never started again by a rearrangement. While a
 * hairline is dragged its new place is written straight into the styles, once a frame,
 * and React hears of it only when it is let go of.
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
}: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const stackEls = useRef(new Map<string, HTMLElement>());
  const panelEls = useRef(new Map<string, HTMLElement>());
  const dividerEls = useRef(new Map<string, HTMLElement>());
  const overlayRef = useRef<HTMLDivElement>(null);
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

  // ── Dragging a tab ──────────────────────────────────────────────────────────────
  const startTab = (event: React.PointerEvent<HTMLElement>, panel: Panel) => {
    if (event.button !== 0) return;
    const element = event.currentTarget;
    const from = { x: event.clientX, y: event.clientY };
    const pointer = event.pointerId;
    let target: { panel: string; zone: Zone; page?: number } | null = null;
    let moving = false;
    const overlay = overlayRef.current;
    const move = (moved: PointerEvent) => {
      if (!moving) {
        if (
          Math.hypot(moved.clientX - from.x, moved.clientY - from.y) <
          DRAG_THRESHOLD
        )
          return;
        moving = true;
        element.setPointerCapture(pointer);
        setDragging(panel.id);
      }
      const container = containerRef.current?.getBoundingClientRect();
      if (!container || !overlay) return;
      const at = {
        x: moved.clientX - container.left,
        y: moved.clientY - container.top,
      };
      // A Tab panel's empty tab, shown above the stacks under it, takes the panel whole.
      const page = emptyPageAt(placedNow.current, at);
      if (page) {
        if (target?.page === page.page && target.panel === page.tab) return;
        target = { panel: page.tab, zone: "center", page: page.page };
        overlay.hidden = false;
        overlay.dataset.zone = "page";
        overlay.dataset.target = page.tab;
        placeElement(overlay, page.rect);
        return;
      }
      // The stack drawn on top: inside a Tab panel, the one in its tab shown.
      const stack = stackAt(placedNow.current, at);
      const shown = stack?.panels[stack.active];
      if (!stack || !shown) {
        target = null;
        if (!overlay.hidden) overlay.hidden = true;
        return;
      }
      // Over a tab bar is into the stack; over a body, by where on it.
      const zone: Zone =
        at.y < stack.body.y ? "center" : dropZone(stack.body, at);
      // Written only when where it would land changes, not at every move.
      if (
        target?.panel === shown.id &&
        target.zone === zone &&
        target.page === undefined &&
        !overlay.hidden
      )
        return;
      target = { panel: shown.id, zone };
      overlay.hidden = false;
      overlay.dataset.zone = zone;
      overlay.dataset.target = shown.id;
      placeElement(overlay, zoneRect(stack.rect, zone));
    };
    const finish = (drop: boolean) => {
      element.removeEventListener("pointermove", move);
      element.removeEventListener("pointerup", up);
      element.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", onEscape, true);
      if (overlay) overlay.hidden = true;
      setDragging(null);
      const tree = layoutRef.current;
      if (!moving) {
        onFocus(panel.id);
        if (tree) onLayout(activateIn(tree, panel.id));
        return;
      }
      if (drop && target && tree) {
        onLayout(
          target.page === undefined
            ? movePanelIn(tree, panel.id, target.panel, target.zone)
            : movePanelToPage(tree, panel.id, target.panel, target.page),
        );
        onFocus(panel.id);
      }
    };
    const up = () => finish(true);
    const cancel = () => finish(false);
    const onEscape = (key: KeyboardEvent) => {
      if (key.key !== "Escape" || !moving) return;
      key.preventDefault();
      key.stopPropagation();
      finish(false);
    };
    element.addEventListener("pointermove", move);
    element.addEventListener("pointerup", up);
    element.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", onEscape, true);
  };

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
        dragging && dragging !== "divider" && "cursor-grabbing select-none",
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
                className="flex h-full min-w-0 flex-1 items-center overflow-x-auto [scrollbar-width:none]"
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
                      onPointerDown={(event) => startTab(event, panel)}
                      onDoubleClick={() =>
                        onMaximise(maximised === panel.id ? null : panel.id)
                      }
                      className={clsx(
                        "relative flex h-full max-w-56 shrink-0 cursor-default touch-none items-center truncate px-3 text-[13px] whitespace-nowrap",
                        active
                          ? isFocused
                            ? "text-indigo-600"
                            : "text-zinc-900"
                          : "text-zinc-400 hover:text-zinc-700",
                        dragging === panel.id && "opacity-40",
                        FOCUS,
                      )}
                    >
                      <span className="truncate">{panelTitle(panel)}</span>
                    </button>
                  );
                })}
              </div>
              {shown && (
                <div
                  className={clsx(
                    // Over the tabs' right end, so a narrow stack's tabs keep their room.
                    "absolute top-0 right-0 flex h-8 items-center gap-0.5 bg-white pr-1 pl-1 transition-opacity duration-150 motion-reduce:transition-none",
                    isFocused || maximised
                      ? "opacity-100"
                      : "pointer-events-none opacity-0 group-focus-within/stack:pointer-events-auto group-focus-within/stack:opacity-100 group-hover/stack:pointer-events-auto group-hover/stack:opacity-100",
                  )}
                >
                  {onAddBeside && (
                    <button
                      type="button"
                      data-testid="panel-add-beside"
                      aria-label={`Add a panel beside ${panelTitle(shown)}`}
                      title="Add a panel beside it"
                      onClick={(event) =>
                        onAddBeside(
                          shown,
                          event.currentTarget,
                          event.detail === 0,
                        )
                      }
                      className={ICON_BUTTON}
                    >
                      <PlusIcon className="size-3.5" />
                    </button>
                  )}
                  {editable(shown) && (
                    <button
                      type="button"
                      aria-label={`Change what ${panelTitle(shown)} shows`}
                      title="Change what it shows"
                      onClick={() => onEdit(shown)}
                      className={ICON_BUTTON}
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
                      className={ICON_BUTTON}
                    >
                      <GearSettingIcon className="size-3.5" />
                    </button>
                  )}
                  {onSplit && (
                    <SplitMenu
                      title={panelTitle(shown)}
                      onSplit={(zone) => onSplit(shown, zone)}
                    />
                  )}
                  <button
                    type="button"
                    aria-label={
                      maximised === shown.id
                        ? `Restore ${panelTitle(shown)}`
                        : `Maximise ${panelTitle(shown)}`
                    }
                    aria-pressed={maximised === shown.id}
                    aria-keyshortcuts={
                      mac ? "Meta+Shift+Enter" : "Control+Shift+Enter"
                    }
                    title={`${maximised === shown.id ? "Restore" : "Fill the page"} (${mac ? "⇧⌘↩" : "Ctrl+Shift+Enter"})`}
                    onClick={() =>
                      onMaximise(maximised === shown.id ? null : shown.id)
                    }
                    className={ICON_BUTTON}
                  >
                    {maximised === shown.id ? (
                      <MinimizeIcon className="size-3.5" />
                    ) : (
                      <MaximizeIcon className="size-3.5" />
                    )}
                  </button>
                  <button
                    type="button"
                    aria-label={`Close ${panelTitle(shown)}`}
                    title="Close"
                    onClick={() => onClose(shown.id)}
                    className={ICON_BUTTON}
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
            onPointerDownCapture={() => onFocus(panel.id)}
            onFocusCapture={() => onFocus(panel.id)}
            className={clsx(
              "absolute overflow-hidden outline-none",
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
              if (now) onLayout(evenSizes(now, divider.path));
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

      <div
        ref={overlayRef}
        data-testid="dashboard-drop"
        hidden
        aria-hidden
        className="pointer-events-none absolute z-40 bg-indigo-500/10 shadow-[inset_0_0_0_1px_rgba(99,102,241,0.6)] will-change-transform"
      />
    </div>
  );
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

const MENU_ROW = `flex h-8 w-full items-center rounded-xl px-2.5 text-left text-[13px] text-zinc-900 hover:bg-zinc-50 ${FOCUS}`;

/** Foxglove's Split right and Split down: a copy of the panel, with its settings, beside it. */
function SplitMenu({
  title,
  onSplit,
}: {
  title: string;
  onSplit: (zone: "right" | "bottom") => void;
}) {
  const [open, setOpen] = useState(false);
  const split = (zone: "right" | "bottom") => {
    setOpen(false);
    onSplit(zone);
  };
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger
        data-testid="panel-more"
        aria-label={`More for ${title}`}
        title="Split"
        className={ICON_BUTTON}
      >
        <MoreIcon className="size-3.5" />
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner
          side="bottom"
          align="end"
          sideOffset={6}
          className="z-50"
        >
          <Popover.Popup
            className={`w-40 origin-(--transform-origin) rounded-2xl bg-white p-1.5 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`}
          >
            <button
              type="button"
              data-testid="panel-split-right"
              onClick={() => split("right")}
              className={MENU_ROW}
            >
              Split right
            </button>
            <button
              type="button"
              data-testid="panel-split-down"
              onClick={() => split("bottom")}
              className={MENU_ROW}
            >
              Split down
            </button>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
