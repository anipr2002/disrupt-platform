import { describe, expect, it } from "vitest";
import scene from "./fixtures/scene-machine.frames.json";
import { type FrameSystem, placeScene } from "./frame-system";
import {
  entryId,
  frameId,
  geometryIds,
  groupId,
  isHidden,
  layerId,
  parseId,
  shapeId,
  shownRows,
  treeKey,
  worldTree,
} from "./world-tree";

const placed = placeScene(scene as FrameSystem, () => 0);
const obstacles = {
  id: "obstacles",
  title: "Obstacles",
  entries: [
    { id: "a", name: "crate", kind: "obstacle" },
    { id: "b", name: "wall", kind: "obstacle" },
  ],
};

describe("ids", () => {
  it("should read back what each kind of id names", () => {
    expect(parseId(frameId("arm1"))).toEqual({ kind: "frame", frame: "arm1" });
    expect(parseId(layerId("drawn"))).toEqual({
      kind: "layer",
      layer: "drawn",
    });
    expect(parseId(entryId("drawn", "ab/cd"))).toEqual({
      kind: "entry",
      layer: "drawn",
      entry: "ab/cd",
    });
    expect(parseId(shapeId("arm1", "wrist_1_link", 2))).toEqual({
      kind: "shape",
      frame: "arm1",
      link: "wrist_1_link",
      index: 2,
    });
    expect(parseId(shapeId("table", null, 0))).toEqual({
      kind: "shape",
      frame: "table",
      link: null,
      index: 0,
    });
  });

  it("should keep a frame's name whole when it holds a bar", () => {
    expect(parseId(shapeId("a|b", null, 1))).toMatchObject({
      frame: "a|b",
      index: 1,
    });
  });

  it("should read back a heading within a layer", () => {
    expect(parseId(groupId("segments", "cam1"))).toEqual({
      kind: "group",
      layer: "segments",
      group: "cam1",
    });
  });

  it("should not read an id of something else", () => {
    expect(parseId("x:nothing")).toBeNull();
    expect(parseId("s:broken")).toBeNull();
  });

  it("should number shapes of the same frame and link in the order they come", () => {
    const g = placed.geometries[0];
    expect(
      geometryIds([g, g, { ...g, link: "other" }, g]).map(
        (id) => parseId(id) as { index: number },
      ),
    ).toMatchObject([{ index: 0 }, { index: 1 }, { index: 0 }, { index: 2 }]);
  });
});

describe("worldTree", () => {
  const tree = worldTree(placed, [obstacles]);

  it("should list every frame under its parent, from the world out", () => {
    const frames = tree.filter((n) => n.id.startsWith("f:"));
    expect(frames.map((n) => [n.name, n.depth])).toEqual([
      ["world", 0],
      ["cam1", 1],
      ["table", 1],
      ["arm1", 2],
      ["gripper1", 3],
      ["ball", 2],
    ]);
    expect(tree.find((n) => n.name === "gripper1")?.parent).toBe(
      frameId("arm1"),
    );
  });

  it("should list an arm's link shapes under the arm, before the frames on it", () => {
    const arm = tree.findIndex((n) => n.id === frameId("arm1"));
    const gripper = tree.findIndex((n) => n.id === frameId("gripper1"));
    const links = tree.slice(arm + 1, gripper);
    expect(links.length).toBeGreaterThan(3);
    for (const link of links) {
      expect(link.id.startsWith("s:arm1|")).toBe(true);
      expect(link.parent).toBe(frameId("arm1"));
      expect(link.kind).toMatch(/capsule|sphere|box/);
    }
  });

  it("should give a frame with only its own shape that shape's kind", () => {
    expect(tree.find((n) => n.name === "table")?.kind).toBe("box");
    expect(tree.find((n) => n.name === "ball")?.kind).toBe("sphere");
    expect(tree.some((n) => n.id === shapeId("table", null, 0))).toBe(false);
  });

  it("should list each layer's things under its title, and skip a layer showing none", () => {
    const tail = worldTree(placed, [
      obstacles,
      { id: "clouds", title: "Point clouds", entries: [] },
    ]).slice(-3);
    expect(tail.map((n) => [n.id, n.depth, n.parent])).toEqual([
      [layerId("obstacles"), 0, null],
      [entryId("obstacles", "a"), 1, layerId("obstacles")],
      [entryId("obstacles", "b"), 1, layerId("obstacles")],
    ]);
  });

  it("should list a layer's grouped things under a heading each, ungrouped ones first", () => {
    const tail = worldTree(placed, [
      {
        id: "obstacles",
        title: "Reported obstacles",
        entries: [
          { id: "a", name: "crate", kind: "box", group: "world" },
          { id: "b", name: "loose", kind: "box" },
          { id: "c", name: "wall", kind: "box", group: "builder" },
          { id: "d", name: "slab", kind: "box", group: "world" },
        ],
      },
    ]).slice(-7);
    expect(tail.map((n) => [n.name, n.depth, n.parent])).toEqual([
      ["Reported obstacles", 0, null],
      ["loose", 1, layerId("obstacles")],
      ["world", 1, layerId("obstacles")],
      ["crate", 2, groupId("obstacles", "world")],
      ["slab", 2, groupId("obstacles", "world")],
      ["builder", 1, layerId("obstacles")],
      ["wall", 2, groupId("obstacles", "builder")],
    ]);
    const nodes = new Map(tail.map((n) => [n.id, n]));
    expect(
      isHidden(
        entryId("obstacles", "a"),
        nodes,
        new Set([groupId("obstacles", "world")]),
      ),
    ).toBe(true);
    expect(
      isHidden(
        entryId("obstacles", "c"),
        nodes,
        new Set([groupId("obstacles", "world")]),
      ),
    ).toBe(false);
  });

  it("should still list the world with no frame system", () => {
    expect(worldTree(null, []).map((n) => n.name)).toEqual(["world"]);
  });
});

describe("shownRows", () => {
  const tree = worldTree(placed, [obstacles]);

  it("should leave out everything under a folded entry", () => {
    const rows = shownRows(tree, new Set([frameId("table")]));
    const names = rows.map((r) => r.name);
    expect(names).toContain("table");
    expect(names).not.toContain("arm1");
    expect(names).not.toContain("gripper1");
    expect(names).toContain("cam1");
    expect(names).toContain("crate");
  });
});

describe("isHidden", () => {
  const tree = worldTree(placed, [obstacles]);
  const nodes = new Map(tree.map((n) => [n.id, n]));

  it("should hide what is under a hidden frame, and nothing beside it", () => {
    const hidden = new Set([frameId("arm1")]);
    expect(isHidden(frameId("gripper1"), nodes, hidden)).toBe(true);
    expect(isHidden(frameId("ball"), nodes, hidden)).toBe(false);
    expect(isHidden(frameId("table"), nodes, hidden)).toBe(false);
  });

  it("should hide a layer's things with the layer", () => {
    const hidden = new Set([layerId("obstacles")]);
    expect(isHidden(entryId("obstacles", "a"), nodes, hidden)).toBe(true);
  });
});

describe("treeKey", () => {
  const tree = worldTree(placed, []);
  const rows = shownRows(tree, new Set());
  const none = new Set<string>();

  it("should go down and up a row, and stop at the ends", () => {
    expect(treeKey(rows, frameId("world"), none, "ArrowDown")).toEqual({
      kind: "select",
      id: frameId("cam1"),
    });
    expect(treeKey(rows, frameId("world"), none, "ArrowUp")).toEqual({
      kind: "select",
      id: frameId("world"),
    });
    expect(treeKey(rows, rows[rows.length - 1].id, none, "ArrowDown")).toEqual({
      kind: "select",
      id: rows[rows.length - 1].id,
    });
  });

  it("should fold an open entry with left, then go to its parent", () => {
    expect(treeKey(rows, frameId("arm1"), none, "ArrowLeft")).toEqual({
      kind: "fold",
      id: frameId("arm1"),
    });
    const folded = new Set([frameId("arm1")]);
    expect(
      treeKey(shownRows(tree, folded), frameId("arm1"), folded, "ArrowLeft"),
    ).toEqual({ kind: "select", id: frameId("table") });
  });

  it("should unfold a folded entry with right, then go into it", () => {
    const folded = new Set([frameId("table")]);
    expect(
      treeKey(shownRows(tree, folded), frameId("table"), folded, "ArrowRight"),
    ).toEqual({ kind: "unfold", id: frameId("table") });
    expect(treeKey(rows, frameId("table"), none, "ArrowRight")).toEqual({
      kind: "select",
      id: frameId("arm1"),
    });
  });

  it("should do nothing with right on an entry with nothing under it", () => {
    expect(treeKey(rows, frameId("ball"), none, "ArrowRight")).toBeNull();
  });

  it("should go to the first and last rows", () => {
    expect(treeKey(rows, frameId("ball"), none, "Home")).toEqual({
      kind: "select",
      id: frameId("world"),
    });
    expect(treeKey(rows, frameId("world"), none, "End")).toEqual({
      kind: "select",
      id: rows[rows.length - 1].id,
    });
  });

  it("should select the first row when nothing is selected", () => {
    expect(treeKey(rows, null, none, "ArrowDown")).toEqual({
      kind: "select",
      id: frameId("world"),
    });
  });

  it("should hide or show the selected entry with H", () => {
    expect(treeKey(rows, frameId("ball"), none, "h")).toEqual({
      kind: "hide",
      id: frameId("ball"),
    });
  });

  it("should leave other keys alone", () => {
    expect(treeKey(rows, frameId("ball"), none, "x")).toBeNull();
  });
});
