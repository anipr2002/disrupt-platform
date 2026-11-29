import { describe, expect, it } from "vitest";
import {
  addRow,
  type Field,
  fieldsOf,
  getAt,
  keyPath,
  moveRow,
  removeRow,
  rowsAt,
  type SettingsTree,
  setAt,
  shownValue,
  take,
  treeProblems,
} from "./settings";

const field = <F extends Field>(f: F) => f;

describe("getAt and setAt", () => {
  const config = {
    imageMode: { imageTopic: "/cam" },
    paths: [{ value: "/a" }],
  };

  it("should read a value down a path of names and indexes", () => {
    expect(getAt(config, ["imageMode", "imageTopic"])).toBe("/cam");
    expect(getAt(config, ["paths", 0, "value"])).toBe("/a");
    expect(getAt(config, ["paths", 3, "value"])).toBeUndefined();
    expect(getAt(config, ["imageMode", 0])).toBeUndefined();
  });

  it("should write a value without changing what it was given", () => {
    const changed = setAt(config, ["paths", 0, "value"], "/b");

    expect(getAt(changed, ["paths", 0, "value"])).toBe("/b");
    expect(config.paths[0].value).toBe("/a");
    expect(getAt(changed, ["imageMode"])).toBe(config.imageMode);
  });

  it("should make the objects and arrays on the way when they are missing", () => {
    expect(setAt({}, ["a", "b"], 1)).toEqual({ a: { b: 1 } });
    expect(setAt({}, ["list", 1], "x")).toEqual({ list: [undefined, "x"] });
  });

  it("should take a key out for undefined", () => {
    expect(setAt({ a: 1, b: 2 }, ["a"], undefined)).toEqual({ b: 2 });
  });

  it("should take a single key as a path of one", () => {
    expect(keyPath("a")).toEqual(["a"]);
    expect(keyPath(["a", 0])).toEqual(["a", 0]);
  });
});

describe("rows of a list", () => {
  const config = { paths: [{ value: "/a" }, { value: "/b" }, { value: "/c" }] };
  const values = (value: unknown) =>
    rowsAt(value, ["paths"]).map((row) => (row as { value: string }).value);

  it("should read no rows from a list that is missing or is not one", () => {
    expect(rowsAt({}, ["paths"])).toEqual([]);
    expect(rowsAt({ paths: "x" }, ["paths"])).toEqual([]);
  });

  it("should add a row after the others, until the most", () => {
    expect(values(addRow(config, ["paths"], { value: "/d" }))).toEqual([
      "/a",
      "/b",
      "/c",
      "/d",
    ]);
    expect(addRow(config, ["paths"], { value: "/d" }, 3)).toBe(config);
  });

  it("should remove a row, and leave the list alone for one it has not", () => {
    expect(values(removeRow(config, ["paths"], 1))).toEqual(["/a", "/c"]);
    expect(removeRow(config, ["paths"], 7)).toBe(config);
  });

  it("should move a row, and leave the list alone for a place it has not", () => {
    expect(values(moveRow(config, ["paths"], 2, 0))).toEqual([
      "/c",
      "/a",
      "/b",
    ]);
    expect(moveRow(config, ["paths"], 0, 3)).toBe(config);
    expect(moveRow(config, ["paths"], 1, 1)).toBe(config);
  });
});

describe("take", () => {
  it("should keep a number within its bounds and say why one is not", () => {
    const speed = field({
      input: "number",
      key: "v",
      label: "Speed",
      min: 0,
      max: 10,
    });

    expect(take(speed, " 2.5 ")).toEqual({ ok: true, value: 2.5 });
    expect(take(speed, "11")).toEqual({ ok: false, problem: "At most 10" });
    expect(take(speed, "-1")).toEqual({ ok: false, problem: "At least 0" });
    expect(take(speed, "fast")).toEqual({
      ok: false,
      problem: "fast is not a number",
    });
  });

  it("should take a number field left empty out of the settings", () => {
    expect(
      take(field({ input: "number", key: "v", label: "Speed" }), ""),
    ).toEqual({
      ok: true,
      value: undefined,
    });
  });

  it("should keep a choice as the value it stands for, not its text", () => {
    const mode = field({
      input: "select",
      key: "m",
      label: "Mode",
      options: [
        { value: 1, label: "One" },
        { value: true, label: "Yes" },
      ],
    });

    expect(take(mode, "1")).toEqual({ ok: true, value: 1 });
    expect(take(mode, "true")).toEqual({ ok: true, value: true });
    expect(take(mode, "2").ok).toBe(false);
  });

  it("should keep a colour written as Foxglove writes one, in lower case", () => {
    const colour = field({ input: "colour", key: "c", label: "Colour" });

    expect(take(colour, "#AABBCC")).toEqual({ ok: true, value: "#aabbcc" });
    expect(take(colour, "#aabbcc80")).toEqual({ ok: true, value: "#aabbcc80" });
    expect(take(colour, "red").ok).toBe(false);
  });

  it("should keep a toggle as true or false", () => {
    const toggle = field({ input: "toggle", key: "t", label: "On" });

    expect(take(toggle, true)).toEqual({ ok: true, value: true });
    expect(take(toggle, "false")).toEqual({ ok: true, value: false });
  });

  it("should keep text, topics and paths as typed", () => {
    expect(
      take(field({ input: "path", key: "p", label: "Path" }), "/a.b"),
    ).toEqual({
      ok: true,
      value: "/a.b",
    });
  });
});

describe("shownValue", () => {
  it("should show a gradient's two ends, black and white where they are not colours", () => {
    const gradient = field({ input: "gradient", key: "g", label: "Gradient" });

    expect(shownValue(gradient, ["#ff0000", "nope"])).toEqual([
      "#ff0000",
      "#ffffff",
    ]);
    expect(shownValue(gradient, undefined)).toEqual(["#000000", "#ffffff"]);
  });

  it("should show nothing for a value of the wrong kind", () => {
    expect(
      shownValue(field({ input: "number", key: "n", label: "N" }), "5"),
    ).toBeNull();
    expect(
      shownValue(field({ input: "text", key: "t", label: "T" }), { a: 1 }),
    ).toBe("");
    expect(
      shownValue(field({ input: "colour", key: "c", label: "C" }), "red"),
    ).toBe("");
    expect(
      shownValue(field({ input: "toggle", key: "o", label: "O" }), "yes"),
    ).toBe(false);
  });
});

describe("fieldsOf", () => {
  const tree: SettingsTree = [
    { input: "text", key: "title", label: "Title" },
    {
      input: "group",
      key: "imageMode",
      label: "Image",
      children: [{ input: "topic", key: "imageTopic", label: "Topic" }],
    },
    {
      input: "list",
      key: "paths",
      label: "Series",
      title: (_, i) => `Series ${i + 1}`,
      make: () => ({ value: "" }),
      addLabel: "Add series",
      children: [{ input: "path", key: "value", label: "Path" }],
    },
  ];

  it("should place each field at its key, a group's under the group's and a list's once per row", () => {
    const placed = fieldsOf(tree, {
      title: "Arm",
      imageMode: { imageTopic: "/cam" },
      paths: [{ value: "/a" }, { value: "/b" }],
    });

    expect(placed.map((p) => [p.path, p.value])).toEqual([
      [["title"], "Arm"],
      [["imageMode", "imageTopic"], "/cam"],
      [["paths", 0, "value"], "/a"],
      [["paths", 1, "value"], "/b"],
    ]);
  });

  it("should place a group with no key at its parent's place", () => {
    const placed = fieldsOf(
      [
        {
          input: "group",
          label: "More",
          children: [{ input: "toggle", key: "on", label: "On" }],
        },
      ],
      { on: true },
    );

    expect(placed.map((p) => p.path)).toEqual([["on"]]);
  });
});

describe("treeProblems", () => {
  it("should find nothing wrong in a sound tree", () => {
    expect(
      treeProblems([
        { input: "text", key: "a", label: "A" },
        {
          input: "group",
          label: "G",
          children: [{ input: "text", key: "a2", label: "A2" }],
        },
      ]),
    ).toEqual([]);
  });

  it("should say what is wrong, and where", () => {
    expect(
      treeProblems([
        { input: "text", key: "a", label: "A" },
        { input: "number", key: "a", label: "Again" },
        { input: "select", key: "s", label: "S", options: [] },
        {
          input: "list",
          key: "l",
          label: "L",
          title: () => "",
          make: () => ({}),
          addLabel: "Add",
          children: [],
        },
        {
          input: "group",
          label: "G",
          children: [{ input: "text", key: "x", label: " " }],
        },
      ]),
    ).toEqual([
      "Again: another setting has its key",
      "S: no choices",
      "L: rows hold nothing",
      "G ›  : no label",
    ]);
  });
});
