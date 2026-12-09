"use client";

import { clsx } from "clsx";
import {
  type ReactNode,
  type Ref,
  useCallback,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import { panelForDropped } from "@/lib/dashboard/dropped";
import {
  activatePage,
  addPage,
  addPanel,
  type Config,
  changePanel,
  findPanel,
  insertIntoPage,
  type Node,
  type Panel,
  removePage,
  removePanel,
  renamePage,
  splitPanel,
  type TabPanel,
} from "@/lib/dashboard/layout";
import { freshPanelId, panelTitle } from "@/lib/dashboard/panels";
import { spotFor } from "@/lib/dashboard/placement";
import {
  arrange,
  suggestionLabel,
  suggestPanels,
} from "@/lib/dashboard/suggest";
import { followTopicDrags } from "@/lib/dashboard/topic-drag";
import { VariableStore, type Variables } from "@/lib/dashboard/variables";
import type { DataLink } from "@/lib/datalink/client";
import { actFor } from "@/lib/live/panel-act";
import type {
  PanelData,
  PanelMoment,
  PanelScripts,
  Source,
  Topic,
} from "@/panels/context";
import type { Dropped } from "@/panels/describe";
import { type PanelEnvironment, RegistryPanel } from "@/panels/host";
import { PANELS } from "@/panels/list";
import { foxgloveName } from "@/panels/names";
import { dropOnto, findDefinition, titleOf } from "@/panels/registry";
import { SettingsPanel } from "@/panels/settings/settings-panel";
import { PlusIcon } from "../icons/bulk/plus";
import { XIcon } from "../icons/bulk/x";
import { SidePanel } from "../ui/side-panel";
import { FOCUS, HAIRLINE, PILL_BUTTON } from "../ui/styles";
import { DashboardGrid, type GridHandle, ROOM } from "./grid";
import {
  type MenuItem,
  menuItems,
  type NewPanel,
  PanelMenu,
} from "./panel-menu";

const NONE: Variables = {};

/** Panels a topic dropped on adds to, rather than replaces what they show. */
const ADDS_TO = new Set(["Plot", "StateTransitions", "3D", "map"]);

/** The most arrangements kept to undo. */
const MOST_UNDO = 100;
/** Changes to one panel's settings this close together are undone as one. */
const ONE_EDIT_MS = 600;
/** How often a source's topics are asked for while a panel may want them. */
const TOPICS_EVERY_MS = 3000;

const randomId = () => crypto.randomUUID().replaceAll("-", "");

type GridProps = Parameters<typeof DashboardGrid>[0];

/** What the page around a dashboard can ask of it. */
export interface PanelDashboardHandle {
  /**
   * Opens the "Add panel" menu at `anchor`, a button of the page's own; what is chosen
   * goes beside the panel focused. From the keyboard (`instant`) it appears at once.
   */
  openMenu(anchor: Element | null, instant: boolean): void;
  /** Puts `next` in place, to be undone like any other change, and focuses `focus`. */
  change(next: Node | null, focus: string | null): void;
  /**
   * A new panel showing `dropped`, the one its schema suits (as a topic dropped on
   * empty space makes), beside the largest panel.
   */
  openDropped(dropped: Dropped): void;
}

interface Props
  extends Omit<
    GridProps,
    | "onAddBeside"
    | "onSettings"
    | "hasSettings"
    | "onSplit"
    | "empty"
    | "gridHandle"
  > {
  /** The dashboard shown; a new one starts a new history of changes. */
  dashboardId: string | null;
  /** The source the dashboard shows. */
  source: Source;
  link: DataLink;
  /** Each panel's own data, by its id. */
  data: (id: string) => PanelData;
  /** The moment the dashboard shows. */
  moment: PanelMoment;
  /** The source's own panels for the "Add panel" menu, before the registry's. */
  extra?: readonly MenuItem[];
  /** Shown with no panels, under what the dashboard says itself. */
  empty?: ReactNode;
  /** For the page around it: its "Add panel" menu, and changes made from outside. */
  handle?: Ref<PanelDashboardHandle>;
  /** The dashboard's variables, which panels' message paths read as `$name`. */
  variables?: Variables;
  /** Keeps variables a panel or a person changed with the dashboard. */
  onVariables?: (next: Variables) => void;
  /** The dashboard's user scripts, for the User Scripts panel; absent for a machine. */
  scripts?: PanelScripts;
}

/**
 * A source's dashboard, as Foxglove's: panels of every kind tiled, dragged by their
 * tabs onto another's edge or middle, resized by the hairlines between them, each with
 * a toolbar on hover (add a panel beside it, its settings, split it, fill the page,
 * close it). Panels of the registry (`src/panels/`) are drawn with their context; a
 * Tab panel's tabs each hold an arrangement; a panel of a type the app does not draw
 * yet keeps its tile and settings.
 *
 * Keys, wherever the keyboard is but in a text field: `,` opens the settings of the
 * panel the keyboard is in, Esc closes them; Cmd+Z (Ctrl+Z) undoes a change to the
 * arrangement or a panel's settings and Cmd+Shift+Z (Ctrl+Shift+Z, Ctrl+Y) does it
 * again.
 */
export function PanelDashboard({
  dashboardId,
  source,
  link,
  data,
  moment,
  extra = [],
  empty,
  layout,
  onLayout,
  focused,
  onFocus,
  placedRef,
  renderPanel,
  mac,
  handle,
  variables = NONE,
  onVariables,
  scripts,
  ...grid
}: Props) {
  // ── Changes, undone and done again ──────────────────────────────────────────────
  const layoutRef = useRef(layout);
  layoutRef.current = layout;
  const history = useRef({
    undo: [] as (Node | null)[],
    redo: [] as (Node | null)[],
    lastKey: null as string | null,
    lastAt: 0,
  });
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new dashboard is what resets it
  useEffect(() => {
    history.current = { undo: [], redo: [], lastKey: null, lastAt: 0 };
  }, [dashboardId]);

  /** Puts `next` in place, to be undone; changes of one `key` close together as one. */
  const change = useCallback(
    (next: Node | null, key: string | null = null) => {
      const now = layoutRef.current;
      if (next === now) return;
      const h = history.current;
      const at = performance.now();
      const joined =
        key !== null && key === h.lastKey && at - h.lastAt < ONE_EDIT_MS;
      if (!joined) {
        h.undo.push(now);
        if (h.undo.length > MOST_UNDO) h.undo.shift();
      }
      h.redo = [];
      h.lastKey = key;
      h.lastAt = at;
      layoutRef.current = next;
      onLayout(next);
    },
    [onLayout],
  );

  const step = useCallback(
    (back: boolean) => {
      const h = history.current;
      const from = back ? h.undo : h.redo;
      const to = back ? h.redo : h.undo;
      if (from.length === 0) return;
      const next = from.pop() ?? null;
      to.push(layoutRef.current);
      h.lastKey = null;
      layoutRef.current = next;
      onLayout(next);
    },
    [onLayout],
  );

  // ── Settings ────────────────────────────────────────────────────────────────────
  const [settingsOf, setSettingsOf] = useState<string | null>(null);
  const editing = settingsOf ? findPanel(layout, settingsOf) : undefined;
  useEffect(() => {
    if (settingsOf && !findPanel(layout, settingsOf)) setSettingsOf(null);
  }, [layout, settingsOf]);
  const hasSettings = useCallback((panel: Panel) => panel.kind === "panel", []);
  const setConfig = useCallback(
    (id: string, config: Config) =>
      change(
        changePanel(layoutRef.current, id, (panel) =>
          panel.kind === "panel" ? { ...panel, config } : panel,
        ),
        `config:${id}`,
      ),
    [change],
  );

  // ── Keys ────────────────────────────────────────────────────────────────────────
  const focusedRef = useRef(focused);
  focusedRef.current = focused;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest("input, textarea, select, [contenteditable=true]"))
        return;
      const command = mac ? event.metaKey : event.ctrlKey;
      const key = event.key.toLowerCase();
      if (command && !event.altKey && (key === "z" || (!mac && key === "y"))) {
        event.preventDefault();
        step(key === "z" && !event.shiftKey);
        return;
      }
      if (event.key === "," && !command && !event.altKey) {
        const id = focusedRef.current;
        const panel = id ? findPanel(layoutRef.current, id) : undefined;
        if (!panel || !hasSettings(panel)) return;
        event.preventDefault();
        setSettingsOf(panel.id);
        return;
      }
      if (event.key === "Escape" && settingsOf) {
        event.preventDefault();
        setSettingsOf(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [mac, step, hasSettings, settingsOf]);

  // ── The source, as panels see it ────────────────────────────────────────────────
  const [topics, setTopics] = useState<readonly Topic[]>([]);
  const wantsTopics = useMemo(
    () =>
      // An empty dashboard offers panels made from them.
      layout === null ||
      JSON.stringify(layout).includes('"kind":"panel"') ||
      editing !== undefined,
    [layout, editing],
  );
  useEffect(() => {
    if (!wantsTopics) return;
    let current = true;
    const ask = () =>
      link
        .sourceTopics()
        .then((listed) => {
          if (!current) return;
          const next = listed
            .map((t) => ({
              name: t.topic,
              schemaName: t.schema,
              encoding: t.encoding,
              schemaEncoding: t.schemaEncoding,
            }))
            .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
          setTopics((now) =>
            JSON.stringify(now) === JSON.stringify(next) ? now : next,
          );
        })
        .catch(() => {});
    void ask();
    const asking = setInterval(ask, TOPICS_EVERY_MS);
    return () => {
      current = false;
      clearInterval(asking);
    };
  }, [link, wantsTopics]);
  const act = useMemo(() => actFor(link, source.kind), [link, source.kind]);
  // Panels read the variables from one store, which is told what the dashboard holds
  // and tells the dashboard what a panel set.
  const [variableStore] = useState(() => {
    const made = new VariableStore();
    made.replace(variables);
    return made;
  });
  variableStore.onChange = onVariables ?? (() => {});
  useEffect(() => variableStore.replace(variables), [variableStore, variables]);
  const environment = useMemo<PanelEnvironment>(
    () => ({
      panels: PANELS,
      source,
      topics,
      moment,
      data,
      act,
      variables: variableStore,
      scripts,
    }),
    [source, topics, moment, data, act, variableStore, scripts],
  );

  // ── Adding panels ───────────────────────────────────────────────────────────────
  const suggestions = useMemo(
    () => (layout === null ? suggestPanels(PANELS, source.kind, topics) : []),
    [layout, source.kind, topics],
  );
  const items = useMemo(
    () => menuItems(PANELS, source.kind, extra),
    [source.kind, extra],
  );
  const [menu, setMenu] = useState<{
    anchor: Element | null;
    near: string | null;
    instant: boolean;
    /** A Tab panel's empty tab to add into, instead of beside a panel. */
    page?: { tab: string; page: number };
  } | null>(null);
  const emptyButton = useRef<HTMLButtonElement>(null);
  const gridHandle = useRef<GridHandle>(null);
  useImperativeHandle(
    handle,
    () => ({
      openMenu: (anchor, instant) => setMenu({ anchor, near: null, instant }),
      openDropped: (dropped) => openDroppedNow.current(dropped),
      change: (next, focus) => {
        change(next);
        if (focus) onFocus(focus);
      },
    }),
    [change, onFocus],
  );
  /** `made` with an id the dashboard does not hold yet. */
  const withId = (made: NewPanel): Panel => {
    const base = made.kind === "panel" ? made.type : made.kind;
    return {
      ...made,
      id: freshPanelId(base, layoutRef.current, randomId),
    } as Panel;
  };
  const add = (
    made: NewPanel,
    near: string | null,
    page?: { tab: string; page: number },
  ) => {
    const now = layoutRef.current;
    const panel = withId(made);
    if (page) {
      const next = insertIntoPage(now, panel, page.tab, page.page);
      if (next === now) return;
      change(next);
      onFocus(panel.id);
      return;
    }
    // Beside the panel whose "+" was pressed; from the bar, beside the largest, so
    // panels added one after another do not each halve the last.
    const spot = spotFor(
      placedRef.current,
      near && findPanel(now, near) ? near : null,
    );
    const next = addPanel(now, panel, spot.near, spot.zone);
    if (next === now) return;
    change(next);
    onFocus(panel.id);
  };

  // ── Topics and paths dragged in ─────────────────────────────────────────────────
  /** A new panel for what was dropped: the one its schema suits (`panelTypeFor`). */
  const panelFromDrop = (dropped: Dropped): NewPanel => {
    const { type, config } = panelForDropped(dropped, source.kind);
    return { kind: "panel", type, config };
  };
  const dragTopic = (event: PointerEvent, dropped: Dropped) => {
    const made = panelFromDrop(dropped);
    gridHandle.current?.dragNew(event, {
      title: dropped.path ?? dropped.topic,
      type: made.kind === "panel" ? titleOf(PANELS, made.type) : "",
      make: () => withId(made),
      onto: (target) => {
        if (target.kind !== "panel") return null;
        const config = dropOnto(PANELS, target.type, target.config, dropped);
        if (!config) return null;
        const title = titleOf(PANELS, target.type);
        return {
          panel: { ...target, config },
          action: ADDS_TO.has(target.type)
            ? `Add to ${title}`
            : `Show in ${title}`,
        };
      },
    });
  };
  const openDroppedNow = useRef((dropped: Dropped) =>
    add(panelFromDrop(dropped), null),
  );
  openDroppedNow.current = (dropped) => add(panelFromDrop(dropped), null);
  const dragTopicNow = useRef(dragTopic);
  dragTopicNow.current = dragTopic;
  useEffect(
    () =>
      followTopicDrags((event, dropped) =>
        dragTopicNow.current(event, dropped),
      ),
    [],
  );

  // ── Drawing panels ──────────────────────────────────────────────────────────────
  const draw = (panel: Panel): ReactNode => {
    if (panel.kind === "panel") {
      return (
        <RegistryPanel
          panel={panel}
          environment={environment}
          onConfig={(config) => setConfig(panel.id, config)}
        />
      );
    }
    if (panel.kind === "tab") {
      return (
        <TabPanelBar
          panel={panel}
          onLayout={(edit) => change(edit(layoutRef.current))}
          onAdd={(anchor, instant, page) =>
            setMenu({
              anchor,
              near: null,
              instant,
              page: { tab: panel.id, page },
            })
          }
        />
      );
    }
    return renderPanel(panel);
  };

  const definition =
    editing?.kind === "panel"
      ? findDefinition(PANELS, editing.type)
      : undefined;

  return (
    <div className="flex min-h-0 flex-1">
      <DashboardGrid
        {...grid}
        gridHandle={gridHandle}
        layout={layout}
        onLayout={(next) => change(next)}
        focused={focused}
        onFocus={onFocus}
        placedRef={placedRef}
        renderPanel={draw}
        mac={mac}
        clear={(panel) => panel.kind !== "panel" && grid.clear(panel)}
        onClose={(id) => change(removePanel(layoutRef.current, id))}
        onAddBeside={(panel, anchor, fromKeys) =>
          setMenu({ anchor, near: panel.id, instant: fromKeys })
        }
        onSettings={(panel) => setSettingsOf(panel.id)}
        hasSettings={hasSettings}
        onSplit={(panel, zone) => {
          const made = splitPanel(layoutRef.current, panel.id, zone, (p) =>
            freshPanelId(
              p.kind === "panel" ? p.type : p.kind,
              layoutRef.current,
              randomId,
            ),
          );
          if (made.id) {
            change(made.layout);
            onFocus(made.id);
          }
        }}
        empty={
          <div className="absolute inset-0 grid place-items-center">
            <div className="flex max-w-lg flex-col items-center gap-4 px-4 text-center">
              <p className="text-[13px] text-zinc-500">Nothing here yet</p>
              {suggestions.length > 0 && (
                <div
                  data-testid="dashboard-suggestions"
                  className="flex flex-wrap justify-center gap-2"
                >
                  {suggestions.map((suggestion) => (
                    <button
                      key={suggestion.type}
                      type="button"
                      data-testid="dashboard-suggestion"
                      data-type={suggestion.type}
                      title={`Add ${suggestion.title} of ${suggestion.topics.join(", ")}`}
                      onClick={() =>
                        add(
                          {
                            kind: "panel",
                            type: suggestion.type,
                            config: suggestion.config,
                          },
                          null,
                        )
                      }
                      className={`${PILL_BUTTON} ${HAIRLINE} max-w-72 gap-1.5 px-3 hover:bg-zinc-50`}
                    >
                      <span className="shrink-0 text-zinc-500">
                        {suggestion.title}
                      </span>
                      <span className="min-w-0 truncate text-zinc-900">
                        {suggestionLabel(suggestion)}
                      </span>
                    </button>
                  ))}
                </div>
              )}
              <div className="flex items-center gap-2">
                <button
                  ref={emptyButton}
                  type="button"
                  data-testid="dashboard-add-first"
                  onClick={(event) =>
                    setMenu({
                      anchor: emptyButton.current,
                      near: null,
                      instant: event.detail === 0,
                    })
                  }
                  className={`${PILL_BUTTON} gap-1 bg-zinc-900 pr-3 pl-2 font-medium text-white hover:bg-zinc-700 ${FOCUS}`}
                >
                  <PlusIcon className="size-3.5" />
                  Add panel
                </button>
                {suggestions.length > 1 && (
                  <button
                    type="button"
                    data-testid="dashboard-suggestions-all"
                    onClick={() => {
                      const made: Panel[] = [];
                      for (const suggestion of suggestions) {
                        const panel: Panel = {
                          kind: "panel",
                          id: freshPanelId(
                            suggestion.type,
                            arrange(made),
                            randomId,
                          ),
                          type: suggestion.type,
                          config: suggestion.config,
                        };
                        made.push(panel);
                      }
                      change(arrange(made));
                      if (made[0]) onFocus(made[0].id);
                    }}
                    className={`${PILL_BUTTON} px-3 text-zinc-700 hover:bg-zinc-100`}
                  >
                    {suggestions.length === 2
                      ? "Add both"
                      : `Add all ${suggestions.length}`}
                  </button>
                )}
              </div>
              {empty}
            </div>
          </div>
        }
      />
      {editing && (
        <SidePanel
          name="settings"
          open
          motion="instant"
          side="right"
          width="w-80"
          onDisplaced={() => setSettingsOf(null)}
        >
          <SettingsPanel
            title={panelTitle(editing)}
            kind={editing.kind === "panel" ? foxgloveName(editing.type) : "Tab"}
            tree={
              definition
                ? definition.settings(editingConfig(editing), topics)
                : null
            }
            config={editingConfig(editing)}
            onChange={(config) => setConfig(editing.id, config)}
            topics={topics}
            link={source.kind === "machine" ? null : link}
            onClose={() => setSettingsOf(null)}
          />
        </SidePanel>
      )}
      <PanelMenu
        open={menu !== null}
        anchor={menu?.anchor ?? null}
        items={items}
        instant={menu?.instant ?? false}
        onChoose={(item, pointer) => {
          // A click slides the rest aside for it; Enter does not.
          if (pointer) gridHandle.current?.slideNext();
          add(item.make(), menu?.near ?? null, menu?.page);
        }}
        onDragStart={(event, item) =>
          gridHandle.current?.dragNew(event, {
            title: item.title,
            type: item.title,
            make: () => withId(item.make()),
            onStart: () => setMenu(null),
          })
        }
        onClose={() => setMenu(null)}
      />
    </div>
  );
}

/** The settings the settings panel edits: the registry's defaults under what is kept. */
function editingConfig(panel: Panel): Config {
  if (panel.kind !== "panel") return {};
  const definition = findDefinition(PANELS, panel.type);
  return definition
    ? { ...structuredClone(definition.defaultConfig), ...panel.config }
    : panel.config;
}

const PAGE_TAB =
  "group/page relative flex h-full max-w-48 shrink-0 cursor-default items-center gap-1 truncate pr-1 pl-3 text-[13px] whitespace-nowrap";

/**
 * Foxglove's Tab panel's own row of tabs, above what its tab shown holds (placed by the
 * grid under it): press one to show it, double-click to rename it, add one, close one.
 */
function TabPanelBar({
  panel,
  onLayout,
  onAdd,
}: {
  panel: TabPanel;
  onLayout: (edit: (layout: Node | null) => Node | null) => void;
  /** Opens "Add panel" at `anchor` to add one into tab `page`. */
  onAdd: (anchor: Element, instant: boolean, page: number) => void;
}) {
  const [renaming, setRenaming] = useState<number | null>(null);
  const [title, setTitle] = useState("");
  const commit = () => {
    if (renaming !== null) {
      const page = renaming;
      onLayout((layout) => renamePage(layout, panel.id, page, title));
    }
    setRenaming(null);
  };
  return (
    <div className="flex size-full flex-col">
      <div
        role="tablist"
        aria-label={`Tabs of ${panelTitle(panel)}`}
        data-testid="tab-panel-bar"
        className="flex shrink-0 items-center border-b border-zinc-100 bg-zinc-50/60 pr-1 [scrollbar-width:none]"
        style={{ height: ROOM.pageBar }}
      >
        <div className="relative isolate flex h-full min-w-0 flex-1 items-center overflow-x-auto [scrollbar-width:none]">
          <SlidingThumb
            on={panel.active}
            look="line"
            className="text-zinc-900"
          />
          {panel.tabs.map((page, index) => {
            const active = index === panel.active;
            const label = page.title || `Tab ${index + 1}`;
            return renaming === index ? (
              <input
                // biome-ignore lint/suspicious/noArrayIndexKey: a tab is its place in the row
                key={index}
                aria-label="Tab title"
                value={title}
                // biome-ignore lint/a11y/noAutofocus: opened to rename the tab
                autoFocus
                onChange={(event) => setTitle(event.target.value)}
                onBlur={commit}
                onKeyDown={(event) => {
                  if (event.key === "Enter") commit();
                  if (event.key === "Escape") setRenaming(null);
                }}
                className={`mx-1 h-6 w-32 rounded-md bg-white px-2 text-[13px] ${FOCUS}`}
              />
            ) : (
              <div
                // biome-ignore lint/suspicious/noArrayIndexKey: as above
                key={index}
                className={clsx(
                  PAGE_TAB,
                  active
                    ? "text-zinc-900"
                    : "text-zinc-400 hover:text-zinc-700",
                )}
              >
                <button
                  type="button"
                  role="tab"
                  data-testid="tab-panel-page"
                  aria-selected={active}
                  title={`${label}. Double-click to rename it.`}
                  onClick={() =>
                    onLayout((layout) => activatePage(layout, panel.id, index))
                  }
                  onDoubleClick={() => {
                    setTitle(page.title);
                    setRenaming(index);
                  }}
                  className={`h-full truncate outline-none ${FOCUS}`}
                >
                  {label}
                </button>
                <button
                  type="button"
                  aria-label={`Close the tab ${label}`}
                  title="Close the tab"
                  onClick={() =>
                    onLayout((layout) => removePage(layout, panel.id, index))
                  }
                  className={clsx(
                    "grid size-5 place-items-center rounded text-zinc-400 hover:bg-zinc-200 hover:text-zinc-700",
                    active
                      ? "opacity-100"
                      : "opacity-0 group-hover/page:opacity-100",
                    FOCUS,
                  )}
                >
                  <XIcon className="size-3" />
                </button>
              </div>
            );
          })}
        </div>
        <button
          type="button"
          data-testid="tab-panel-add"
          aria-label="Add a tab"
          title="Add a tab"
          onClick={() =>
            onLayout((layout) =>
              addPage(layout, panel.id, `Tab ${panel.tabs.length + 1}`),
            )
          }
          className="grid size-6 place-items-center rounded-md text-zinc-400 hover:bg-zinc-200 hover:text-zinc-700"
        >
          <PlusIcon className="size-3.5" />
        </button>
      </div>
      {panel.tabs.length === 0 ? (
        <p className="px-3 py-2 text-[13px] text-zinc-500">
          No tabs. Add one, then drag panels into it.
        </p>
      ) : (
        !panel.tabs[panel.active]?.layout && (
          <div
            data-testid="tab-panel-empty"
            className="flex flex-1 flex-col items-center justify-center gap-3 px-4 text-center"
          >
            <p className="text-[13px] text-zinc-500">
              Nothing in this tab yet. Add a panel, or drag one here by its
              title.
            </p>
            <button
              type="button"
              data-testid="tab-panel-add-first"
              onClick={(event) =>
                onAdd(event.currentTarget, event.detail === 0, panel.active)
              }
              className={`${PILL_BUTTON} gap-1 bg-zinc-900 pr-3 pl-2 font-medium text-white hover:bg-zinc-700 ${FOCUS}`}
            >
              <PlusIcon className="size-3.5" />
              Add panel
            </button>
          </div>
        )
      )}
    </div>
  );
}
