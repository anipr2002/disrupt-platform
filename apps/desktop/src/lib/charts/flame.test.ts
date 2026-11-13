import { describe, expect, it } from "vitest";
import { type FrameNode, flameLayout, focusOn, totalSamples } from "./flame";

const tree: FrameNode = {
  name: "root",
  self: 0,
  children: [
    {
      name: "a",
      self: 10,
      children: [{ name: "a1", self: 30, children: [] }],
    },
    { name: "b", self: 60, children: [] },
  ],
};

const byName = (name: string) =>
  flameLayout(tree).find((block) => block.name === name);

describe("flameLayout", () => {
  it("spreads the root across the whole width", () => {
    expect(byName("root")).toMatchObject({
      depth: 0,
      x0: 0,
      x1: 1,
      value: 100,
    });
  });

  it("counts a frame's samples as its own plus everything it called", () => {
    expect(byName("a")?.value).toBe(40);
  });

  it("gives each frame a width in proportion to its samples", () => {
    expect([byName("a"), byName("b")].map((b) => b && b.x1 - b.x0)).toEqual([
      0.4, 0.6,
    ]);
  });

  it("puts the frames a function called side by side, in order, under it", () => {
    expect([byName("a"), byName("b")].map((b) => b?.x0)).toEqual([0, 0.4]);
  });

  it("puts a called frame one row below its caller, starting where it starts", () => {
    expect(byName("a1")).toMatchObject({ depth: 2, x0: 0, x1: 0.3 });
  });

  it("keeps every frame inside the frame that called it", () => {
    const blocks = flameLayout(tree);
    const outside = blocks.filter((block) => {
      const parent = blocks.find((p) => p.id === block.parentId);
      return parent && (block.x0 < parent.x0 || block.x1 > parent.x1 + 1e-12);
    });

    expect(outside).toEqual([]);
  });

  it("leaves out frames too narrow to see, and everything under them", () => {
    const names = flameLayout(tree, { minWidth: 0.35 }).map((b) => b.name);

    expect(names).toEqual(["root", "a", "b"]);
  });

  it("tells apart two frames with the same name called from the same place", () => {
    const repeated: FrameNode = {
      name: "root",
      self: 0,
      children: [
        { name: "poll", self: 1, children: [] },
        { name: "poll", self: 1, children: [] },
      ],
    };

    const ids = flameLayout(repeated).map((block) => block.id);

    expect(new Set(ids).size).toBe(3);
  });

  it("draws nothing for a tree with no samples", () => {
    expect(flameLayout({ name: "root", self: 0, children: [] })).toEqual([]);
  });
});

describe("flameLayout paths", () => {
  it("gives each frame the names that lead to it from the root", () => {
    const blocks = flameLayout(tree);

    expect(blocks.map((block) => block.path)).toEqual([
      [],
      ["a"],
      ["a", "a1"],
      ["b"],
    ]);
  });

  it("keeps a name with a slash in it whole", () => {
    const blocks = flameLayout({
      name: "all",
      self: 0,
      children: [{ name: "robot1/camera", self: 1, children: [] }],
    });

    expect(blocks[1].path).toEqual(["robot1/camera"]);
  });
});

describe("focusOn", () => {
  const tree: FrameNode = {
    name: "all",
    self: 0,
    children: [
      {
        name: "server",
        self: 1,
        children: [{ name: "plan", self: 4, children: [] }],
      },
      { name: "camera", self: 2, children: [] },
    ],
  };

  it("finds the call a path of names leads to", () => {
    expect(focusOn(tree, ["server", "plan"])).toEqual({
      node: tree.children[0].children[0],
      path: ["server", "plan"],
    });
  });

  it("stays at the root for an empty path", () => {
    expect(focusOn(tree, [])).toEqual({ node: tree, path: [] });
  });

  it("stops at the deepest call that still exists", () => {
    // The planner stopped being sampled; its caller is still there.
    expect(focusOn(tree, ["server", "solve"])).toEqual({
      node: tree.children[0],
      path: ["server"],
    });
  });
});

describe("totalSamples", () => {
  it("counts a call and everything under it", () => {
    expect(
      totalSamples({
        name: "a",
        self: 1,
        children: [{ name: "b", self: 2, children: [] }],
      }),
    ).toBe(3);
  });
});
