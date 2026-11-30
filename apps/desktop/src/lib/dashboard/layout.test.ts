import { describe, expect, it } from "vitest";
import {
  activate,
  addPanel,
  changePanel,
  DEEPEST,
  depthOf,
  dragDivider,
  dropZone,
  evenSizes,
  insertPanel,
  loadDashboard,
  MOST_PANELS,
  movePanel,
  type Node,
  neighbour,
  nodeAt,
  normalised,
  type Panel,
  panelsOf,
  place,
  type Rect,
  removePanel,
  serializeDashboard,
  setSizes,
  shownPanels,
  stackPath,
  type Tabs,
  zoneRect,
} from "./layout";

const log = (id: string): Panel => ({ kind: "log", id });
const tabs = (...ids: string[]): Tabs => ({
  kind: "tabs",
  panels: ids.map(log),
  active: 0,
});
const row = (...children: Node[]): Node => ({
  kind: "split",
  direction: "row",
  children,
  sizes: children.map(() => 1 / children.length),
});
const column = (...children: Node[]): Node => ({
  kind: "split",
  direction: "column",
  children,
  sizes: children.map(() => 1 / children.length),
});

/** The tree as text: `[a b]` a stack, `row(…)` and `col(…)` splits. */
function shape(node: Node | null): string {
  if (!node) return "∅";
  if (node.kind === "tabs")
    return `[${node.panels.map((p) => (p.id === node.panels[node.active].id ? `${p.id}*` : p.id)).join(" ")}]`;
  return `${node.direction === "row" ? "row" : "col"}(${node.children.map(shape).join(", ")})`;
}

describe("insertPanel", () => {
  it("should make a stack of the first panel", () => {
    expect(shape(insertPanel(null, log("a"), null, "center"))).toBe("[a*]");
  });

  it("should put a panel dropped on the middle into the stack as the tab shown", () => {
    expect(shape(insertPanel(tabs("a"), log("b"), "a", "center"))).toBe(
      "[a b*]",
    );
  });

  it("should split a stack in a row for a drop on its right edge", () => {
    expect(shape(insertPanel(tabs("a"), log("b"), "a", "right"))).toBe(
      "row([a*], [b*])",
    );
  });

  it("should put a panel dropped on the top edge above", () => {
    expect(shape(insertPanel(tabs("a"), log("b"), "a", "top"))).toBe(
      "col([b*], [a*])",
    );
  });

  it("should add one more child to a split along the same line, halving the target", () => {
    const made = insertPanel(row(tabs("a"), tabs("b")), log("c"), "a", "right");

    expect(shape(made)).toBe("row([a*], [c*], [b*])");
    expect(made.kind === "split" && made.sizes).toEqual([0.25, 0.25, 0.5]);
  });

  it("should nest a split across the line", () => {
    expect(
      shape(insertPanel(row(tabs("a"), tabs("b")), log("c"), "b", "bottom")),
    ).toBe("row([a*], col([b*], [c*]))");
  });

  it("should put it in the stack when an edge would nest deeper than the engine keeps", () => {
    let node: Node = tabs("p0");
    for (let i = 1; depthOf(node) < DEEPEST; i++) {
      node = insertPanel(
        node,
        log(`p${i}`),
        `p${i - 1}`,
        i % 2 ? "right" : "bottom",
      );
    }
    const last = panelsOf(node).at(-1)?.id ?? "";
    const path = stackPath(node, last) ?? [];
    const parent = nodeAt(node, path.slice(0, -1));
    // Across its parent's line, which would nest one deeper.
    const across = parent?.kind === "split" && parent.direction === "row";

    const made = insertPanel(
      node,
      log("deep"),
      last,
      across ? "bottom" : "right",
    );

    expect(depthOf(made)).toBeLessThanOrEqual(DEEPEST);
    expect(stackPath(made, "deep")).toEqual(stackPath(made, last));
  });
});

describe("removePanel", () => {
  it("should leave nothing when the last panel goes", () => {
    expect(removePanel(tabs("a"), "a")).toBeNull();
  });

  it("should collapse a split left with one child", () => {
    expect(shape(removePanel(row(tabs("a"), tabs("b")), "b"))).toBe("[a*]");
  });

  it("should give the room of a stack that goes to the others, in proportion", () => {
    const node: Node = {
      kind: "split",
      direction: "row",
      children: [tabs("a"), tabs("b"), tabs("c")],
      sizes: [0.2, 0.2, 0.6],
    };

    const left = removePanel(node, "c");

    expect(left?.kind === "split" && left.sizes).toEqual([0.5, 0.5]);
  });

  it("should show the tab beside the one closed", () => {
    const stack: Tabs = { ...tabs("a", "b", "c"), active: 1 };

    expect(shape(removePanel(stack, "b"))).toBe("[a c*]");
    expect(shape(removePanel({ ...stack, active: 2 }, "c"))).toBe("[a b*]");
    expect(shape(removePanel({ ...stack, active: 2 }, "a"))).toBe("[b c*]");
  });

  it("should join a nested split along the same line into its parent once the split between goes", () => {
    const node = row(tabs("a"), column(tabs("x"), row(tabs("b"), tabs("c"))));

    expect(shape(removePanel(node, "x"))).toBe("row([a*], [b*], [c*])");
  });
});

describe("movePanel", () => {
  it("should move a panel to another stack's edge, collapsing where it was", () => {
    const node = row(tabs("a"), column(tabs("b"), tabs("c")));

    expect(shape(movePanel(node, "c", "a", "left"))).toBe(
      "row([c*], [a*], [b*])",
    );
  });

  it("should stack a panel as a tab when dropped in the middle", () => {
    expect(
      shape(movePanel(row(tabs("a"), tabs("b")), "b", "a", "center")),
    ).toBe("[a b*]");
  });

  it("should split its own stack when dropped on its own stack's edge", () => {
    expect(shape(movePanel(tabs("a", "b"), "b", "b", "bottom"))).toBe(
      "col([a*], [b*])",
    );
  });

  it("should change nothing when dropped on a stack it is alone in", () => {
    const node = row(tabs("a"), tabs("b"));

    expect(movePanel(node, "a", "a", "right")).toBe(node);
    expect(movePanel(tabs("a", "b"), "a", "b", "center")).toEqual(
      tabs("a", "b"),
    );
  });
});

describe("addPanel", () => {
  it("should split the panel it is added near", () => {
    expect(
      shape(addPanel(row(tabs("a"), tabs("b")), log("c"), "a", "bottom")),
    ).toBe("row(col([a*], [c*]), [b*])");
  });

  it("should add beside the last panel when none is near", () => {
    expect(
      shape(addPanel(row(tabs("a"), tabs("b")), log("c"), null, "right")),
    ).toBe("row([a*], [b*], [c*])");
  });

  it("should refuse one more than a dashboard holds", () => {
    let node: Node = tabs("p0");
    for (let i = 1; i < MOST_PANELS; i++)
      node = addPanel(node, log(`p${i}`), `p${i - 1}`, "center");

    expect(addPanel(node, log("extra"), null, "right")).toBe(node);
  });
});

describe("activate and changePanel", () => {
  it("should show the tab asked for", () => {
    expect(shape(activate(tabs("a", "b"), "b"))).toBe("[a b*]");
  });

  it("should change what a panel shows and keep where it is", () => {
    const node = row(tabs("a"), {
      kind: "tabs",
      panels: [{ kind: "plot", id: "p", signals: [] }],
      active: 0,
    });

    const changed = changePanel(node, "p", (p) =>
      p.kind === "plot" ? { ...p, signals: ["motor1/position"] } : p,
    );

    expect(panelsOf(changed)[1]).toEqual({
      kind: "plot",
      id: "p",
      signals: ["motor1/position"],
    });
  });
});

describe("sizes", () => {
  it("should keep shares adding up to 1", () => {
    expect(normalised([2, 2, 4])).toEqual([0.25, 0.25, 0.5]);
  });

  it("should give a share that is not a number the mean of the others", () => {
    expect(normalised([1, Number.NaN, 1])).toEqual([1 / 3, 1 / 3, 1 / 3]);
    expect(normalised([0, -1])).toEqual([0.5, 0.5]);
  });

  it("should move a divider between its two neighbours only", () => {
    expect(dragDivider([0.25, 0.25, 0.5], 0, 0.1, 0.05)).toEqual([
      0.35, 0.15000000000000002, 0.5,
    ]);
  });

  it("should stop a divider where a neighbour reaches the least share", () => {
    expect(dragDivider([0.5, 0.5], 0, 0.9, 0.1)).toEqual([
      0.9, 0.09999999999999998,
    ]);
    expect(dragDivider([0.5, 0.5], 0, -0.9, 0.1)).toEqual([0.1, 0.9]);
  });

  it("should leave neighbours too small to share the least alone", () => {
    expect(dragDivider([0.05, 0.05, 0.9], 0, 0.01, 0.1)).toEqual([
      0.05, 0.05, 0.9,
    ]);
  });

  it("should even out a split", () => {
    const node = setSizes(row(tabs("a"), tabs("b"), tabs("c")), [], [1, 2, 7]);

    const even = evenSizes(node, []);

    expect(even.kind === "split" && even.sizes).toEqual([1 / 3, 1 / 3, 1 / 3]);
  });
});

describe("place", () => {
  const box: Rect = { x: 0, y: 0, width: 1001, height: 600 };
  const room = { tabBar: 30, divider: 1, pageBar: 24 };

  it("should give every pixel to a panel or a divider, edges meeting exactly", () => {
    const placed = place(row(tabs("a"), tabs("b"), tabs("c")), box, room);

    const across = [
      ...placed.stacks.map((s) => s.rect),
      ...placed.dividers.map((d) => d.rect),
    ].sort((p, q) => p.x - q.x);
    let edge = 0;
    for (const rect of across) {
      expect(rect.x).toBe(edge);
      edge += rect.width;
    }
    expect(edge).toBe(1001);
  });

  it("should put each panel shown under its stack's tab bar", () => {
    const placed = place(column(tabs("a", "b"), tabs("c")), box, room);

    expect(placed.panels.get("a")).toEqual({
      x: 0,
      y: 30,
      width: 1001,
      height: 270,
    });
    expect(placed.panels.has("b")).toBe(false);
    expect(placed.panels.get("c")).toEqual({
      x: 0,
      y: 331,
      width: 1001,
      height: 269,
    });
  });

  it("should place a divider between each pair, across the whole split", () => {
    const placed = place(row(tabs("a"), tabs("b")), box, room);

    expect(placed.dividers).toEqual([
      {
        path: [],
        index: 0,
        direction: "row",
        rect: { x: 500, y: 0, width: 1, height: 600 },
        span: box,
        level: 0,
      },
    ]);
  });

  it("should give a maximised panel's stack the whole box and place nothing else", () => {
    const placed = place(row(tabs("a"), tabs("b")), box, room, "b");

    expect(placed.stacks.map((s) => s.rect)).toEqual([box]);
    expect([...placed.panels.keys()]).toEqual(["b"]);
    expect(placed.dividers).toEqual([]);
  });
});

describe("dropZone", () => {
  const rect: Rect = { x: 100, y: 100, width: 400, height: 200 };

  it.each([
    [{ x: 110, y: 200 }, "left"],
    [{ x: 490, y: 200 }, "right"],
    [{ x: 300, y: 110 }, "top"],
    [{ x: 300, y: 290 }, "bottom"],
    [{ x: 300, y: 200 }, "center"],
    [{ x: 105, y: 120 }, "left"],
    [{ x: 220, y: 200 }, "center"],
  ] as const)("should put %o on the %s", (point, zone) => {
    expect(dropZone(rect, point)).toBe(zone);
  });

  it("should give a half for an edge and the whole for the middle", () => {
    expect(zoneRect(rect, "right")).toEqual({
      x: 300,
      y: 100,
      width: 200,
      height: 200,
    });
    expect(zoneRect(rect, "center")).toBe(rect);
  });
});

describe("neighbour", () => {
  // a | b
  // a | c
  const rects = new Map<string, Rect>([
    ["a", { x: 0, y: 0, width: 100, height: 200 }],
    ["b", { x: 101, y: 0, width: 100, height: 99 }],
    ["c", { x: 101, y: 100, width: 100, height: 100 }],
  ]);

  it("should go to the panel straight across", () => {
    expect(neighbour(rects, "c", "left")).toBe("a");
    expect(neighbour(rects, "b", "down")).toBe("c");
    expect(neighbour(rects, "c", "up")).toBe("b");
  });

  it("should go to the nearest when several lie that way", () => {
    expect(neighbour(rects, "a", "right")).toBe("b");
  });

  it("should go to the one sharing most of its side when several are equally near", () => {
    // s | k        s: 0–120 high, p: 121–200; k: 0–99, c: 100–200
    // p | c
    const uneven = new Map<string, Rect>([
      ["s", { x: 0, y: 0, width: 100, height: 120 }],
      ["p", { x: 0, y: 121, width: 100, height: 79 }],
      ["k", { x: 101, y: 0, width: 100, height: 99 }],
      ["c", { x: 101, y: 100, width: 100, height: 100 }],
    ]);

    expect(neighbour(uneven, "c", "left")).toBe("p");
    expect(neighbour(uneven, "k", "left")).toBe("s");
  });

  it("should go to the nearer of two columns that way", () => {
    const columns = new Map<string, Rect>([
      ["a", { x: 0, y: 0, width: 100, height: 100 }],
      ["b", { x: 101, y: 50, width: 100, height: 100 }],
      ["c", { x: 202, y: 0, width: 100, height: 100 }],
    ]);

    expect(neighbour(columns, "a", "right")).toBe("b");
  });

  it("should go nowhere at the edge", () => {
    expect(neighbour(rects, "a", "left")).toBeNull();
    expect(neighbour(rects, "a", "up")).toBeNull();
  });
});

describe("shownPanels", () => {
  it("should list each stack's active panel", () => {
    expect(
      shownPanels(row({ ...tabs("a", "b"), active: 1 }, tabs("c"))).map(
        (p) => p.id,
      ),
    ).toEqual(["b", "c"]);
  });
});

describe("loadDashboard", () => {
  it("should keep the user scripts that have a name and code, and leave out the rest", () => {
    const read = loadDashboard({
      id: "d1",
      name: "Bench",
      layout: null,
      userNodes: {
        s1: { name: "Doubled", sourceCode: "x", extra: 1 },
        s2: { name: "No code" },
        s3: "not a script",
      },
    });

    expect(read?.userNodes).toEqual({
      s1: { name: "Doubled", sourceCode: "x", extra: 1 },
    });
    expect(loadDashboard({ id: "d2", name: "B", layout: null })).not.toHaveProperty(
      "userNodes",
    );
  });

  it("should read back what it wrote", () => {
    const dashboard = {
      id: "d1",
      name: "Arm",
      layout: row(tabs("a"), {
        kind: "tabs",
        active: 0,
        panels: [{ kind: "camera", id: "c", camera: "cam1" }],
      }),
    };

    expect(loadDashboard(JSON.parse(serializeDashboard(dashboard)))).toEqual(
      dashboard,
    );
  });

  it("should read a Raw Messages panel by its topic, and drop one with none", () => {
    const kept = {
      id: "d1",
      name: "Bridge",
      layout: {
        kind: "tabs",
        active: 0,
        panels: [
          { kind: "raw_messages", id: "r", topic: "/fixture/pose" },
          { kind: "raw_messages", id: "q", topic: " " },
        ],
      },
    };

    expect(loadDashboard(kept)?.layout).toEqual({
      kind: "tabs",
      active: 0,
      panels: [{ kind: "raw_messages", id: "r", topic: "/fixture/pose" }],
    });
  });

  it("should read an older shape, kept before sizes were, as even shares", () => {
    const kept = {
      id: "d1",
      name: "Arm",
      layout: {
        kind: "split",
        direction: "column",
        children: [
          { kind: "tabs", panels: [{ kind: "scene", id: "s" }] },
          { kind: "tabs", panels: [{ kind: "log", id: "l" }], active: 0 },
        ],
      },
    };

    expect(loadDashboard(kept)?.layout).toEqual({
      kind: "split",
      direction: "column",
      children: [
        { kind: "tabs", panels: [{ kind: "scene", id: "s" }], active: 0 },
        { kind: "tabs", panels: [{ kind: "log", id: "l" }], active: 0 },
      ],
      sizes: [0.5, 0.5],
    });
  });

  it("should leave out a panel it cannot show, and the stack and split it empties", () => {
    const kept = {
      id: "d1",
      name: "Arm",
      layout: {
        kind: "split",
        direction: "row",
        sizes: [0.3, 0.7],
        children: [
          { kind: "tabs", active: 0, panels: [{ kind: "map", id: "m" }] },
          { kind: "tabs", active: 0, panels: [{ kind: "log", id: "l" }] },
        ],
      },
    };

    expect(loadDashboard(kept)?.layout).toEqual(tabs("l"));
  });

  it("should keep the first of two panels with one id", () => {
    const kept = {
      id: "d",
      name: "x",
      layout: { kind: "tabs", active: 1, panels: [log("a"), log("a")] },
    };

    expect(loadDashboard(kept)?.layout).toEqual(tabs("a"));
  });

  it("should refuse what has no id it can use", () => {
    expect(loadDashboard({ name: "Arm", layout: null })).toBeNull();
    expect(loadDashboard({ id: "a/b", name: "Arm", layout: null })).toBeNull();
    expect(loadDashboard("Arm")).toBeNull();
  });

  it("should keep at most as many signals as a plot has colours", () => {
    const kept = {
      id: "d",
      name: "x",
      layout: {
        kind: "tabs",
        active: 0,
        panels: [
          {
            kind: "plot",
            id: "p",
            signals: Array.from({ length: 12 }, (_, i) => `s${i}`),
          },
        ],
      },
    };

    const panel = panelsOf(loadDashboard(kept)?.layout ?? null)[0];

    expect(panel.kind === "plot" && panel.signals.length).toBe(8);
  });
});
