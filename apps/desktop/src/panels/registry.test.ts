import { describe, expect, it } from "vitest";
import { checkDefinition } from "./check-definition";
import { PANELS } from "./list";
import { extensionOf, foxgloveName } from "./names";
import {
  type AnyPanel,
  configOf,
  definePanel,
  findDefinition,
  panelsFor,
  searchPanels,
  titleOf,
} from "./registry";

const fake = (type: string, title: string, words = "Shows things"): AnyPanel =>
  definePanel({
    type,
    title,
    words,
    sources: ["bridge"],
    defaultConfig: {},
    settings: () => [],
    load: () => Promise.resolve({ default: () => null }),
  });

describe("the list of panels", () => {
  it.each(
    PANELS.map((p) => [p.type, p]),
  )("should hold a sound definition of %s", (_, panel) => {
    checkDefinition(panel);
  });

  it("should hold each type once", () => {
    const types = PANELS.map((p) => p.type);

    expect(new Set(types).size).toBe(types.length);
  });

  // Imports every panel cold (three.js, xterm, the map's tiles): about 2 s alone, and
  // past Vitest's 5 s while the whole suite runs beside it.
  it("should load each panel's component", { timeout: 20_000 }, async () => {
    for (const panel of PANELS) {
      const loaded = await panel.load();
      expect(typeof loaded.default).toBe("function");
    }
  });
});

describe("findDefinition and titleOf", () => {
  const panels = [
    fake("Markdown", "Markdown"),
    fake("SourceInfo", "Data Source Info"),
  ];

  it("should find a panel by Foxglove's type for it", () => {
    expect(findDefinition(panels, "SourceInfo")?.title).toBe(
      "Data Source Info",
    );
    expect(findDefinition(panels, "Gauge")).toBeUndefined();
  });

  it("should name a type the app draws by its title, and others as Foxglove does", () => {
    expect(titleOf(panels, "SourceInfo")).toBe("Data Source Info");
    expect(titleOf(panels, "StateTransitions")).toBe("State Transitions");
    expect(titleOf(panels, "acme.Robot Arm")).toBe("Robot Arm");
  });
});

describe("foxgloveName and extensionOf", () => {
  it("should name Foxglove's own types as its menu does", () => {
    expect(foxgloveName("RosOut")).toBe("Log");
    expect(foxgloveName("map")).toBe("Map");
    expect(extensionOf("RosOut")).toBeNull();
  });

  it("should name an extension's panel by its part after the last dot", () => {
    expect(foxgloveName("foxglove.virtual-joystick.Virtual Joystick")).toBe(
      "Virtual Joystick",
    );
    expect(extensionOf("foxglove.virtual-joystick.Virtual Joystick")).toBe(
      "foxglove.virtual-joystick",
    );
  });

  it("should name a type it does not know by the type itself", () => {
    expect(foxgloveName("Mystery")).toBe("Mystery");
    expect(foxgloveName(".odd")).toBe(".odd");
    expect(extensionOf("odd.")).toBeNull();
  });
});

describe("panelsFor", () => {
  it("should keep the panels that work on a source, in order", () => {
    const panels = [
      { ...fake("A", "A"), sources: ["bridge", "file"] as const },
      { ...fake("B", "B"), sources: ["machine"] as const },
      { ...fake("C", "C"), sources: ["file"] as const },
    ];

    expect(panelsFor(panels, "file").map((p) => p.type)).toEqual(["A", "C"]);
  });
});

describe("searchPanels", () => {
  const panels = [
    fake("Markdown", "Markdown", "Notes in Markdown, beside the data"),
    fake(
      "SourceInfo",
      "Data Source Info",
      "The source's topics and their schemas",
    ),
    fake(
      "StateTransitions",
      "State Transitions",
      "A signal's states over time",
    ),
  ];

  it("should give every panel in order with nothing typed", () => {
    expect(searchPanels(panels, " ").map((p) => p.type)).toEqual([
      "Markdown",
      "SourceInfo",
      "StateTransitions",
    ]);
  });

  it("should find a panel by letters of its title", () => {
    expect(searchPanels(panels, "data src").map((p) => p.type)).toContain(
      "SourceInfo",
    );
    expect(searchPanels(panels, "mark")[0]?.type).toBe("Markdown");
  });

  it("should put a match on the title before a match on the words", () => {
    expect(searchPanels(panels, "state")[0]?.type).toBe("StateTransitions");
    expect(searchPanels(panels, "schemas").map((p) => p.type)).toEqual([
      "SourceInfo",
    ]);
  });

  it("should find nothing for what no panel says", () => {
    expect(searchPanels(panels, "zzzz")).toEqual([]);
  });
});

describe("configOf", () => {
  const definition = definePanel<{ a: number; list: number[]; b?: string }>({
    ...fake("X", "X"),
    defaultConfig: { a: 1, list: [1, 2] },
    settings: () => [],
    load: () => Promise.resolve({ default: () => null }),
  });

  it("should read a key the dashboard left out as its default", () => {
    expect(configOf(definition, { b: "kept" })).toEqual({
      a: 1,
      list: [1, 2],
      b: "kept",
    });
  });

  it("should let what the dashboard keeps win over the default", () => {
    expect(configOf(definition, { a: 5 }).a).toBe(5);
  });

  it("should give each panel defaults of its own, not shared", () => {
    const config = configOf(definition, {});
    config.list.push(3);

    expect(definition.defaultConfig.list).toEqual([1, 2]);
  });
});
