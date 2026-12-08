import { describe, expect, it } from "vitest";
import { SERIES_COLORS } from "../workbench/palette";
import {
  chosenOf,
  chosenText,
  type EventType,
  optionsOf,
  problemsOf,
  readTypes,
  typeColor,
  typeOf,
  typeProblem,
  withType,
} from "./event-types";

const SLIP: EventType = {
  name: "slip",
  color: 2,
  properties: [
    {
      key: "surface",
      kind: "select",
      required: true,
      options: ["tile", "carpet"],
    },
    { key: "speed", kind: "number", required: false, options: [] },
    { key: "recovered", kind: "boolean", required: false, options: [] },
    {
      key: "tags",
      kind: "multi_select",
      required: false,
      options: ["left", "right"],
    },
  ],
};

describe("readTypes", () => {
  it("should read types as the engine sends them, filling what an older one leaves out", () => {
    expect(
      readTypes({
        types: [
          {
            name: "slip",
            color: 2,
            properties: [{ key: "a", kind: "number" }],
          },
        ],
      }),
    ).toEqual([
      {
        name: "slip",
        color: 2,
        properties: [
          { key: "a", kind: "number", required: false, options: [] },
        ],
      },
    ]);
    expect(readTypes({})).toEqual([]);
  });
});

describe("typeOf and typeColor", () => {
  it("should find the type an event's type property names, in its colour", () => {
    expect(typeOf([SLIP], { type: " slip " })).toBe(SLIP);
    expect(typeOf([SLIP], { type: "fall" })).toBeNull();
    expect(typeOf([SLIP], {})).toBeNull();
    expect(typeColor(SLIP)).toBe(SERIES_COLORS[2]);
  });
});

describe("problemsOf", () => {
  it("should say a required property is missing, in the engine's words", () => {
    expect(problemsOf(SLIP, {})).toEqual({
      surface: "`surface` is required by the type `slip`",
    });
  });

  it("should say which values are not of their kind", () => {
    expect(
      problemsOf(SLIP, {
        surface: "ice",
        speed: "fast",
        recovered: "yes",
        tags: '["left","up"]',
      }),
    ).toEqual({
      surface: "`surface` must be one of tile, carpet",
      speed: "`speed` must be a number",
      recovered: "`recovered` must be true or false",
      tags: "`tags` offers no `up`: it offers left, right",
    });
  });

  it("should find nothing wrong with values as their kinds are written", () => {
    expect(
      problemsOf(SLIP, {
        surface: "tile",
        speed: "-1.5e2",
        recovered: "false",
        tags: '["right"]',
      }),
    ).toEqual({});
  });
});

describe("choices of several", () => {
  it("should be kept as a JSON list, and nothing for none", () => {
    expect(chosenText(["a", "b"])).toBe('["a","b"]');
    expect(chosenText([])).toBe("");
    expect(chosenOf('["a","b"]')).toEqual(["a", "b"]);
    expect(chosenOf("a")).toEqual([]);
    expect(chosenOf(undefined)).toEqual([]);
  });

  it("should take options typed one to a line or between commas", () => {
    expect(optionsOf("tile, carpet\n grass ,,")).toEqual([
      "tile",
      "carpet",
      "grass",
    ]);
  });
});

describe("withType", () => {
  it("should set or take away the type, keeping every other property", () => {
    expect(withType({ name: "a", type: "fall" }, SLIP)).toEqual({
      name: "a",
      type: "slip",
    });
    expect(withType({ name: "a", type: "slip" }, null)).toEqual({ name: "a" });
  });
});

describe("typeProblem", () => {
  it("should say why a type cannot be kept, as the engine would", () => {
    expect(typeProblem({ ...SLIP, name: " " }, [])).toBe("a type needs a name");
    expect(typeProblem(SLIP, [SLIP])).toBe(
      "there is already a type named `slip`",
    );
    expect(
      typeProblem(
        {
          ...SLIP,
          properties: [
            { key: "type", kind: "text", required: false, options: [] },
          ],
        },
        [],
      ),
    ).toContain("names the event's type");
    expect(
      typeProblem(
        {
          ...SLIP,
          properties: [
            { key: "s", kind: "select", required: false, options: [" "] },
          ],
        },
        [],
      ),
    ).toBe("`s` is a choice, so it needs options");
    expect(typeProblem(SLIP, [])).toBeNull();
  });
});
