"use client";

import { Popover } from "@base-ui/react/popover";
import uFuzzy from "@leeoniya/ufuzzy";
import { clsx } from "clsx";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import type { Panel } from "@/lib/dashboard/layout";
import type { SourceKind } from "@/panels/context";
import { FOXGLOVE_NAMES } from "@/panels/names";
import { type AnyPanel, panelsFor } from "@/panels/registry";
import { BarChartIcon } from "../icons/bulk/bar-chart";
import { BoxIcon } from "../icons/bulk/box";
import { BullMarketIcon } from "../icons/bulk/bull-market";
import { CategoryIcon } from "../icons/bulk/category";
import { ChartActivityCircleNotificationIcon } from "../icons/bulk/chart-activity-circle-notification";
import { CircleClockIcon } from "../icons/bulk/circle-clock";
import { CodeScanerIcon } from "../icons/bulk/code-scaner";
import { Filter1Icon } from "../icons/bulk/filter-1";
import { Filter2Icon } from "../icons/bulk/filter-2";
import { GamingControllerIcon } from "../icons/bulk/gaming-controller";
import { ImageIcon } from "../icons/bulk/image";
import { InfoCircleIcon } from "../icons/bulk/info-circle";
import { LedgerBinderIcon } from "../icons/bulk/ledger-binder";
import { LightbulbIcon } from "../icons/bulk/lightbulb";
import { MapMarkerLocationIcon } from "../icons/bulk/map-marker-location";
import { PencilIcon } from "../icons/bulk/pencil";
import { SendIcon } from "../icons/bulk/send";
import { Share1Icon } from "../icons/bulk/share-1";
import { Share2Icon } from "../icons/bulk/share-2";
import { ShieldVerifyIcon } from "../icons/bulk/shield-verify";
import { SquareListIcon } from "../icons/bulk/square-list";
import { TransferHorizontalyIcon } from "../icons/bulk/transfer-horizontaly";
import { FLOATING, FOCUS } from "../ui/styles";

/** A panel as the menu offers it, before it has an id. */
export type NewPanel =
  | Omit<Extract<Panel, { kind: "panel" }>, "id">
  | Omit<Extract<Panel, { kind: "tab" }>, "id">
  | Omit<Extract<Panel, { kind: "plot" }>, "id">;

/** One row of the menu. */
export interface MenuItem {
  key: string;
  title: string;
  words: string;
  /** False for a panel the app keeps but does not draw yet. */
  drawn: boolean;
  make: () => NewPanel;
}

/**
 * A bridge's own panels, offered until the registry draws their types. None now: the
 * registry draws Plot, Image and Raw Messages (`src/panels/`). A dashboard that already
 * holds the bridge's own Plot or Raw Messages still draws them.
 */
export const BRIDGE_PANELS: readonly MenuItem[] = [];

/** Foxglove's own words for the panels the app does not draw yet. */
const WORDS: Record<string, string> = {
  "3D": "Transforms, markers, point clouds, robot models, maps",
  Image: "Camera pictures and video, with annotations",
  Plot: "Numbers from message paths over time",
  StateTransitions: "A signal's states over time",
  Gauge: "A value on a dial or a bar",
  Indicator: "A value's colour by rules",
  Table: "An array as sortable rows",
  RawMessages: "A message as a tree",
  RosOut: "Log messages, filtered by level and node",
  Teleop: "Twist messages from a pad",
  Publish: "A message written as JSON",
  CallService: "A service called with JSON",
  Parameters: "Parameters read and written",
  DiagnosticSummary: "Every diagnostic's status",
  DiagnosticStatusPanel: "One diagnostic in detail",
  map: "GNSS fixes and GeoJSON on map tiles",
  TopicGraph: "Nodes, topics and services",
  TransformTree: "Frames and their parents",
  Audio: "Sound from audio messages",
  GlobalVariableSliderPanel: "A variable set by a slider",
  NodePlayground: "TypeScript turning topics into topics",
  TwoDimensionalPlot: "Points of one series against another",
  PlaybackPerformance: "How fast playback runs",
};

/** Foxglove's types never offered: legacy ones, and Tab, which is offered as itself. */
const NOT_OFFERED = new Set(["3D Panel", "ImageViewPanel", "Tab"]);

/**
 * What the "Add panel" menu offers on a source of `kind`: the panels the registry draws
 * there, the source's own `extra` panels, a Tab panel, and then every other Foxglove
 * panel, which keeps its tile and settings and says it is not available yet.
 */
export function menuItems(
  panels: readonly AnyPanel[],
  kind: SourceKind,
  extra: readonly MenuItem[],
): MenuItem[] {
  const drawn: MenuItem[] = panelsFor(panels, kind).map((definition) => ({
    key: definition.type,
    title: definition.title,
    words: definition.words,
    drawn: true,
    make: () => ({
      kind: "panel",
      type: definition.type,
      config: structuredClone(definition.defaultConfig) as Record<
        string,
        unknown
      >,
    }),
  }));
  const tab: MenuItem = {
    key: "Tab",
    title: "Tab",
    words: "Named tabs, each holding panels of its own",
    drawn: true,
    make: () => ({
      kind: "tab",
      tabs: [{ title: "Tab 1", layout: null }],
      active: 0,
    }),
  };
  // A source's own panel gives way to the registry's of the same type.
  const registered = new Set(drawn.map((d) => d.key));
  const own = extra.filter((e) => !registered.has(e.key));
  const known = new Set([...registered, ...own.map((e) => e.key)]);
  const later: MenuItem[] = Object.entries(FOXGLOVE_NAMES)
    .filter(([type]) => !known.has(type) && !NOT_OFFERED.has(type))
    .sort(([, a], [, b]) => a.localeCompare(b))
    .map(([type, title]) => ({
      key: type,
      title,
      words: WORDS[type] ?? "",
      drawn: false,
      make: () => ({ kind: "panel", type, config: {} }),
    }));
  return [...own, ...drawn, tab, ...later];
}

const fuzzy = new uFuzzy({ intraIns: 2, intraChars: "[a-z\\d' -]" });

/** The items matching `query` by title, then by their words, best first. */
export function findItems(
  items: readonly MenuItem[],
  query: string,
): MenuItem[] {
  if (query.trim() === "") return [...items];
  const rank = (haystack: string[]) => {
    const [matches, info, order] = fuzzy.search(haystack, query, 1);
    if (!matches) return [];
    return info && order ? order.map((at) => info.idx[at]) : matches;
  };
  const byTitle = rank(items.map((i) => i.title));
  const byWords = rank(
    items.map((i) => `${i.title} ${i.key} ${i.words}`),
  ).filter((i) => !byTitle.includes(i));
  return [...byTitle, ...byWords].map((i) => items[i]);
}

type Icon = (props: { className?: string }) => ReactNode;

/** Each panel's icon in the menu, by Foxglove's type. */
const ICONS: Record<string, Icon> = {
  Plot: BullMarketIcon,
  RawMessages: CodeScanerIcon,
  Table: LedgerBinderIcon,
  Gauge: CircleClockIcon,
  Indicator: LightbulbIcon,
  StateTransitions: BarChartIcon,
  RosOut: SquareListIcon,
  DiagnosticSummary: ShieldVerifyIcon,
  DiagnosticStatusPanel: ChartActivityCircleNotificationIcon,
  "3D": BoxIcon,
  Image: ImageIcon,
  map: MapMarkerLocationIcon,
  TransformTree: Share2Icon,
  TopicGraph: Share1Icon,
  SourceInfo: InfoCircleIcon,
  Teleop: GamingControllerIcon,
  Publish: SendIcon,
  CallService: TransferHorizontalyIcon,
  Parameters: Filter2Icon,
  GlobalVariableSliderPanel: Filter1Icon,
  Markdown: PencilIcon,
  Tab: CategoryIcon,
};

/** The menu's groups, in order, by Foxglove's types; a type in none goes under Data. */
const GROUPS: readonly [string, readonly string[]][] = [
  [
    "Data",
    [
      "Plot",
      "RawMessages",
      "Table",
      "Gauge",
      "Indicator",
      "StateTransitions",
      "RosOut",
      "DiagnosticSummary",
      "DiagnosticStatusPanel",
    ],
  ],
  [
    "Robot",
    ["3D", "Image", "map", "TransformTree", "TopicGraph", "SourceInfo"],
  ],
  [
    "Control",
    [
      "Teleop",
      "Publish",
      "CallService",
      "Parameters",
      "GlobalVariableSliderPanel",
    ],
  ],
  ["Notes and layout", ["Markdown", "Tab"]],
];

/** `items` in the menu's groups, each headed by its name, for the menu with nothing typed. */
export function grouped(
  items: readonly MenuItem[],
): { group: string; items: MenuItem[] }[] {
  const placed = new Set<string>();
  const groups = GROUPS.map(([group, types]) => {
    const found = types.flatMap((type) => {
      const item = items.find((i) => i.key === type);
      if (!item) return [];
      placed.add(type);
      return [item];
    });
    return { group, items: found };
  });
  const rest = items.filter((i) => !placed.has(i.key));
  groups[0].items.push(...rest);
  return groups.filter((g) => g.items.length > 0);
}

const POPUP = `flex max-h-[min(36rem,80vh)] w-[26rem] origin-(--transform-origin) flex-col rounded-[20px] bg-white p-2 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 data-instant:transition-none motion-reduce:transition-none ${FLOATING}`;

/**
 * The "Add panel" menu: every panel the source can show, in groups (Data, Robot,
 * Control, Notes and layout), one line each with its icon, found by typing (uFuzzy), the
 * arrows and Enter to choose. Panels the app does not draw yet are not offered: they come
 * only with a Foxglove layout. A row
 * clicked adds its panel beside the one selected; dragged out of the menu, it is
 * dropped onto the dashboard where the person chooses (`onDragStart`).
 */
export function PanelMenu({
  open,
  anchor,
  items,
  instant,
  onChoose,
  onDragStart,
  onClose,
}: {
  open: boolean;
  anchor: Element | null;
  items: readonly MenuItem[];
  /** Opened from the keyboard: appears at once. */
  instant: boolean;
  /** `pointer`: chosen by a click rather than Enter. */
  onChoose: (item: MenuItem, pointer: boolean) => void;
  /** A row pressed: the dashboard follows the press, and drags it once it moves. */
  onDragStart?: (event: PointerEvent, item: MenuItem) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => {
    if (open) {
      setQuery("");
      setAt(0);
    }
  }, [open]);
  // Panels the app does not draw yet open only from a layout, never from here.
  const offered = useMemo(() => items.filter((item) => item.drawn), [items]);
  // With nothing typed, the panels in their groups; typed, the best matches first.
  const found = useMemo(
    () =>
      query.trim() === ""
        ? grouped(offered).flatMap((g) => g.items)
        : findItems(offered, query),
    [offered, query],
  );
  const shown = useMemo(() => {
    const headings = new Map<string, string>();
    if (query.trim() === "")
      for (const g of grouped(offered)) headings.set(g.items[0].key, g.group);
    return found.map((item, index) => ({
      item,
      index,
      heading: headings.get(item.key) ?? null,
    }));
  }, [found, offered, query]);
  useEffect(() => {
    list.current
      ?.querySelector<HTMLElement>(`[data-index="${at}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [at]);

  const choose = (item: MenuItem | undefined, pointer: boolean) => {
    if (!item) return;
    onChoose(item, pointer);
    onClose();
  };

  return (
    <Popover.Root
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
    >
      <Popover.Portal>
        <Popover.Positioner
          anchor={anchor}
          side="bottom"
          align="start"
          sideOffset={6}
          collisionPadding={12}
          className="z-50"
        >
          <Popover.Popup
            data-testid="panel-menu"
            data-instant={instant || undefined}
            className={POPUP}
          >
            <input
              aria-label="Find a panel"
              placeholder="Find a panel"
              value={query}
              // biome-ignore lint/a11y/noAutofocus: opened to choose a panel
              autoFocus
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => {
                setQuery(event.target.value);
                setAt(0);
              }}
              onKeyDown={(event) => {
                if (event.key === "ArrowDown") {
                  event.preventDefault();
                  setAt((now) => Math.min(now + 1, found.length - 1));
                } else if (event.key === "ArrowUp") {
                  event.preventDefault();
                  setAt((now) => Math.max(now - 1, 0));
                } else if (event.key === "Home" && query === "") {
                  event.preventDefault();
                  setAt(0);
                } else if (event.key === "End" && query === "") {
                  event.preventDefault();
                  setAt(Math.max(found.length - 1, 0));
                } else if (event.key === "Enter") {
                  event.preventDefault();
                  choose(found[at], false);
                }
              }}
              className={`mx-1 mb-1.5 h-8 shrink-0 rounded-lg bg-zinc-100 px-2.5 text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`}
            />
            <ul ref={list} className="flex min-h-0 flex-col overflow-y-auto">
              {shown.map(({ item, index, heading }) => {
                const Icon = ICONS[item.key];
                return (
                  <li key={item.key}>
                    {heading && (
                      <p className="px-2.5 pt-2.5 pb-1 text-[12px] text-zinc-400 first:pt-1">
                        {heading}
                      </p>
                    )}
                    <button
                      type="button"
                      data-testid="panel-menu-item"
                      data-type={item.key}
                      data-index={index}
                      title={`${item.title}: ${item.words}. Click to add it beside the panel selected, or drag it onto the dashboard.`}
                      onMouseMove={() => setAt(index)}
                      onPointerDown={(event) => {
                        if (event.button === 0)
                          onDragStart?.(event.nativeEvent, item);
                      }}
                      onClick={(event) => choose(item, event.detail > 0)}
                      className={clsx(
                        "flex h-8 w-full min-w-0 cursor-grab items-center gap-2 rounded-xl px-2.5 text-left active:cursor-grabbing",
                        index === at && "bg-zinc-100",
                        FOCUS,
                      )}
                    >
                      <span className="grid size-4 shrink-0 place-items-center text-zinc-400">
                        {Icon && <Icon className="size-4" />}
                      </span>
                      <span className="shrink-0 text-zinc-900">
                        {item.title}
                      </span>
                      {item.words && (
                        <span className="min-w-0 truncate text-zinc-400">
                          {item.words}
                        </span>
                      )}
                    </button>
                  </li>
                );
              })}
              {found.length === 0 && (
                <p className="px-2.5 py-1.5 text-zinc-500">No panel matches.</p>
              )}
            </ul>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
