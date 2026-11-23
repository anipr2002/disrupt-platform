import { describe, expect, it } from "vitest";
import { choicesToSend, parseChoices, withChoice } from "./base-choices";

describe("parseChoices", () => {
  it("reads what was kept", () => {
    expect(
      parseChoices('{"localhost:8080":{"rover":"gps","cart":null}}'),
    ).toEqual({ "localhost:8080": { rover: "gps", cart: null } });
  });

  it("drops what is not a choice", () => {
    expect(parseChoices('{"a":{"rover":3},"b":[1]}')).toEqual({ a: {} });
  });

  it("forgets what cannot be read", () => {
    expect(parseChoices("{nope")).toEqual({});
    expect(parseChoices(null)).toEqual({});
    expect(parseChoices("[1]")).toEqual({});
  });
});

describe("withChoice", () => {
  it("keeps a choice by machine and base", () => {
    expect(withChoice({}, "m", "rover", { source: "odometry" })).toEqual({
      m: { rover: "odometry" },
    });
  });

  it("keeps a choice of nothing", () => {
    expect(withChoice({}, "m", "rover", { source: null })).toEqual({
      m: { rover: null },
    });
  });

  it("forgets the choice when the app is to choose again", () => {
    expect(
      withChoice({ m: { rover: "gps" } }, "m", "rover", "automatic"),
    ).toEqual({});
  });
});

describe("choicesToSend", () => {
  const kept = { m: { rover: "gps", cart: null } };

  it("sends each remembered choice the engine does not hold", () => {
    expect(
      choicesToSend(kept, "m", [
        { base: "rover", source: "odometry", how: "configuration" },
        { base: "cart", source: "slam", how: "only" },
      ]),
    ).toEqual([
      { base: "rover", choice: { source: "gps" } },
      { base: "cart", choice: { source: null } },
    ]);
  });

  it("sends nothing the engine already holds", () => {
    expect(
      choicesToSend(kept, "m", [
        { base: "rover", source: "gps", how: "chosen" },
        { base: "cart", source: null, how: "chosen" },
      ]),
    ).toEqual([]);
  });

  it("leaves bases with no choice, and other machines', alone", () => {
    expect(
      choicesToSend(kept, "other", [
        { base: "rover", source: "odometry", how: "configuration" },
      ]),
    ).toEqual([]);
  });

  it("sends a choice the app happens to agree with, so it holds when things change", () => {
    expect(
      choicesToSend(kept, "m", [
        { base: "rover", source: "gps", how: "mounted" },
      ]),
    ).toEqual([{ base: "rover", choice: { source: "gps" } }]);
  });
});
