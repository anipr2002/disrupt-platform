import { describe, expect, it } from "vitest";
import {
  activatePage,
  addPage,
  addPanel,
  DEEPEST,
  depthOf,
  emptyPageAt,
  findPanel,
  type GenericPanel,
  holds,
  insertIntoPage,
  loadDashboard,
  MOST_PANELS,
  movePage,
  movePanel,
  movePanelToPage,
  type Node,
  nodeAt,
  type Panel,
  panelsOf,
  pathKey,
  place,
  removePage,
  removePanel,
  renamePage,
  serializeDashboard,
  shownPanels,
  splitPanel,
  stackAt,
  stackPath,
  type TabPanel,
  type Tabs,
} from "./layout";

const log = (id: string): Panel => ({ kind: "log", id });
const stack = (...panels: Panel[]): Tabs => ({
  kind: "tabs",
  panels,
  active: 0,
});
const tabs = (...ids: string[]): Tabs => stack(...ids.map(log));
const row = (...children: Node[]): Node => ({
  kind: "split",
  direction: "row",
  children,
  sizes: children.map(() => 1 / children.length),
});
const tabPanel = (
  id: string,
  pages: [string, Node | null][],
  active = 0,
): TabPanel => ({
  kind: "tab",
  id,
  tabs: pages.map(([title, layout]) => ({ title, layout })),
  active,
});
const generic = (id: string, type: string, config = {}): GenericPanel => ({
  kind: "panel",
  id,
  type,
  config,
});
const ids = (node: Node | null) => panelsOf(node).map((p) => p.id);
const tabOf = (node: Node | null, id: string) => {
  const found = findPanel(node, id);
  if (found?.kind !== "tab") throw new Error(`${id} is not a Tab panel`);
  return found;
};

/** A dashboard of `a` beside a Tab panel `t` whose tabs hold `[x]` and `[y z]`. */
const dashboard = (): Node =>
  row(
    tabs("a"),
    stack(
      tabPanel("t", [
        ["Arm", tabs("x")],
        ["Base", row(tabs("y"), tabs("z"))],
      ]),
    ),
  );

describe("reading a tree with Tab panels", () => {
  it("should list a Tab panel before the panels its tabs hold, hidden tabs too", () => {
    expect(ids(dashboard())).toEqual(["a", "t", "x", "y", "z"]);
  });

  it("should find the stack of a panel inside a Tab panel's tab", () => {
    const path = stackPath(dashboard(), "z");

    expect(path).toEqual([1, { panel: 0, page: 1 }, 1]);
    expect(path && nodeAt(dashboard(), path)).toEqual(tabs("z"));
  });

  it("should give each path a key of its own", () => {
    expect(pathKey([1, { panel: 0, page: 1 }, 1])).not.toBe(
      pathKey([1, { panel: 1, page: 0 }, 1]),
    );
  });

  it("should count a Tab panel's tab as a level below its stack", () => {
    expect(depthOf(dashboard())).toBe(4);
  });

  it("should show what the Tab panel's tab shown holds, and nothing of the others", () => {
    expect(shownPanels(dashboard()).map((p) => p.id)).toEqual(["a", "t", "x"]);
  });

  it("should say a Tab panel holds what its tabs hold", () => {
    const t = tabOf(dashboard(), "t");

    expect([holds(t, "t"), holds(t, "z"), holds(t, "a")]).toEqual([
      true,
      true,
      false,
    ]);
  });
});

describe("changing a tree with Tab panels", () => {
  it("should take a panel out of a Tab panel's tab and close up the split there", () => {
    const tab = tabOf(removePanel(dashboard(), "y"), "t");

    expect(tab.tabs[1].layout).toEqual(tabs("z"));
  });

  it("should leave a Tab panel's tab empty when its last panel goes", () => {
    const tab = tabOf(removePanel(dashboard(), "x"), "t");

    expect(tab.tabs[0]).toEqual({ title: "Arm", layout: null });
  });

  it("should take everything a Tab panel holds out with it", () => {
    expect(ids(removePanel(dashboard(), "t"))).toEqual(["a"]);
  });

  it("should move a panel out of a Tab panel's tab onto the dashboard", () => {
    const moved = movePanel(dashboard(), "x", "a", "bottom");

    expect(ids(moved)).toEqual(["a", "x", "t", "y", "z"]);
    expect(tabOf(moved, "t").tabs[0].layout).toBeNull();
  });

  it("should split a stack inside a Tab panel's tab for a drop on its edge", () => {
    const moved = movePanel(dashboard(), "a", "x", "right");

    expect(tabOf(moved, "t").tabs[0].layout).toEqual(row(tabs("x"), tabs("a")));
  });

  it("should never put a Tab panel inside itself", () => {
    const tree = dashboard();

    expect(movePanel(tree, "t", "x", "center")).toBe(tree);
    expect(movePanelToPage(tree, "t", "t", 0)).toBe(tree);
  });

  it("should put a panel alone in an empty tab and show that tab", () => {
    const tree = row(
      tabs("a"),
      stack(
        tabPanel("t", [
          ["One", tabs("x")],
          ["Two", null],
        ]),
      ),
    );

    const moved = movePanelToPage(tree, "a", "t", 1);

    const tab = tabOf(moved, "t");
    expect([tab.active, tab.tabs[1].layout]).toEqual([1, tabs("a")]);
  });

  it("should put a panel at the right of what a tab already holds", () => {
    const tab = tabOf(insertIntoPage(dashboard(), log("n"), "t", 0), "t");

    expect(tab.tabs[0].layout).toEqual(row(tabs("x"), tabs("n")));
  });

  it("should refuse to put a panel into a tab past the most a dashboard holds", () => {
    const full = row(
      stack(...Array.from({ length: MOST_PANELS - 1 }, (_, i) => log(`p${i}`))),
      stack(tabPanel("t", [["One", null]])),
    );

    expect(insertIntoPage(full, log("n"), "t", 0)).toBe(full);
  });

  it("should add, rename, move and remove a Tab panel's tabs, keeping the one shown", () => {
    let tree: Node | null = dashboard();
    tree = addPage(tree, "t", "Camera");
    expect(tabOf(tree, "t").active).toBe(2);
    tree = renamePage(tree, "t", 2, "  Wrist camera ");
    tree = movePage(tree, "t", 2, 0);
    const moved = tabOf(tree, "t");
    expect(moved.tabs.map((p) => p.title)).toEqual([
      "Wrist camera",
      "Arm",
      "Base",
    ]);
    expect(moved.active).toBe(0);
    tree = activatePage(tree, "t", 2);
    tree = removePage(tree, "t", 2);
    const after = tabOf(tree, "t");
    expect([after.tabs.map((p) => p.title), after.active]).toEqual([
      ["Wrist camera", "Arm"],
      1,
    ]);
    expect(ids(tree)).toEqual(["a", "t", "x"]);
  });
});

describe("splitPanel", () => {
  it("should put a copy of the panel with its settings beside it", () => {
    const tree = stack(generic("m", "Markdown", { markdown: "# Hi" }));

    const made = splitPanel(tree, "m", "right", () => "m2");

    expect(made.id).toBe("m2");
    expect(made.layout).toEqual(
      row(
        stack(generic("m", "Markdown", { markdown: "# Hi" })),
        stack(generic("m2", "Markdown", { markdown: "# Hi" })),
      ),
    );
  });

  it("should copy settings, not share them", () => {
    const config = { list: [1] };
    const made = splitPanel(
      stack(generic("m", "Plot", config)),
      "m",
      "bottom",
      () => "n",
    );

    const copy = findPanel(made.layout, "n");
    expect(copy?.kind === "panel" && copy.config.list).not.toBe(config.list);
  });

  it("should copy a Tab panel with its tabs' titles but none of what they hold", () => {
    const made = splitPanel(dashboard(), "t", "right", () => "t2");

    const copy = tabOf(made.layout, "t2");
    expect(copy.tabs).toEqual([
      { title: "Arm", layout: null },
      { title: "Base", layout: null },
    ]);
  });

  it("should refuse once the dashboard is full", () => {
    const full = stack(
      ...Array.from({ length: MOST_PANELS }, (_, i) => log(`p${i}`)),
    );

    expect(splitPanel(full, "p0", "right", () => "copy")).toEqual({
      layout: full,
      id: null,
    });
  });
});

describe("addPanel", () => {
  it("should count what a Tab panel holds toward the most", () => {
    const most = stack(
      ...Array.from({ length: MOST_PANELS - 2 }, (_, i) => log(`p${i}`)),
    );
    const big = tabPanel("t", [["One", tabs("x", "y")]]);

    expect(addPanel(most, big, "p0", "right")).toBe(most);
  });
});

describe("placing a Tab panel", () => {
  const room = { tabBar: 30, divider: 1, pageBar: 24 };
  const box = { x: 0, y: 0, width: 1001, height: 600 };

  it("should place what its tab shown holds inside it, under its row of tabs", () => {
    const placed = place(dashboard(), box, room);

    const t = placed.panels.get("t");
    const x = placed.panels.get("x");
    expect(t).toEqual({ x: 501, y: 30, width: 500, height: 570 });
    expect(x).toEqual({
      x: 501,
      y: 30 + 24 + 30,
      width: 500,
      height: 570 - 24 - 30,
    });
    expect([placed.levels.get("t"), placed.levels.get("x")]).toEqual([0, 1]);
    expect(placed.panels.has("y")).toBe(false);
  });

  it("should find the stack drawn on top, inside the Tab panel", () => {
    const placed = place(dashboard(), box, room);

    expect(
      stackAt(placed, { x: 700, y: 300 })?.panels.map((p) => p.id),
    ).toEqual(["x"]);
    expect(stackAt(placed, { x: 700, y: 10 })?.panels.map((p) => p.id)).toEqual(
      ["t"],
    );
  });

  it("should offer an empty tab shown as somewhere to drop", () => {
    const tree = row(tabs("a"), stack(tabPanel("t", [["One", null]])));

    const placed = place(tree, box, room);

    expect(emptyPageAt(placed, { x: 700, y: 300 })).toMatchObject({
      tab: "t",
      page: 0,
    });
    expect(emptyPageAt(placed, { x: 100, y: 300 })).toBeUndefined();
  });
});

describe("loading Tab and generic panels", () => {
  it("should read back what it wrote", () => {
    const kept = {
      id: "d",
      name: "Bridge",
      layout: row(
        stack(generic("g", "Gauge", { path: "/speed.data", maxValue: 3 })),
        stack(
          tabPanel(
            "t",
            [
              ["Arm", tabs("x")],
              ["", null],
            ],
            1,
          ),
        ),
      ),
    };

    expect(loadDashboard(JSON.parse(serializeDashboard(kept)))).toEqual(kept);
  });

  it("should keep a panel of a type the app does not draw, with its settings", () => {
    const kept = {
      id: "d",
      name: "x",
      layout: stack(
        generic("j", "virtual-joystick.Virtual Joystick", { rate: 10 }),
      ),
    };

    expect(loadDashboard(kept)?.layout).toEqual(kept.layout);
  });

  it("should leave out a generic panel with no type, or typed Tab", () => {
    const kept = {
      id: "d",
      name: "x",
      layout: stack(log("a"), generic("b", " "), generic("c", "Tab")),
    };

    expect(ids(loadDashboard(kept)?.layout ?? null)).toEqual(["a"]);
  });

  it("should not let a panel inside a Tab panel take the Tab panel's id", () => {
    const kept = {
      id: "d",
      name: "x",
      layout: stack(tabPanel("t", [["One", tabs("t", "u")]])),
    };

    expect(ids(loadDashboard(kept)?.layout ?? null)).toEqual(["t", "u"]);
  });

  it("should read a Tab panel's tab nested too deep as empty", () => {
    let inner: Node = tabs("leaf");
    for (let n = 0; n < DEEPEST; n++)
      inner = stack(tabPanel(`t${n}`, [["x", inner]]));

    const read = loadDashboard({ id: "d", name: "x", layout: inner });

    expect(ids(read?.layout ?? null)).not.toContain("leaf");
    expect(depthOf(read?.layout ?? null)).toBeLessThanOrEqual(DEEPEST);
  });

  it("should show a tab that is there when the one kept is not", () => {
    const kept = {
      id: "d",
      name: "x",
      layout: stack({ ...tabPanel("t", [["One", null]]), active: 4 }),
    };

    expect(tabOf(loadDashboard(kept)?.layout ?? null, "t").active).toBe(0);
  });
});
