import { describe, expect, it } from "vitest";
import {
  arrange,
  hiddenCount,
  hide,
  MOST_KEPT,
  moveSelection,
  NO_ARRANGEMENT,
  readArrangement,
  setValue,
  showAll,
  togglePin,
  writeArrangement,
} from "./rows";

const tracks = ["/a", "/b", "/c", "/d"].map((topic) => ({ topic }));
const topics = (rows: { topic: string }[]) => rows.map((r) => r.topic);

describe("arrange", () => {
  it("should keep the source's order when nothing was done", () => {
    expect(topics(arrange(tracks, NO_ARRANGEMENT))).toEqual([
      "/a",
      "/b",
      "/c",
      "/d",
    ]);
  });

  it("should put pinned rows first, in the order they were pinned", () => {
    const pinned = togglePin(togglePin(NO_ARRANGEMENT, "/c"), "/b");

    expect(topics(arrange(tracks, pinned))).toEqual(["/c", "/b", "/a", "/d"]);
  });

  it("should leave hidden rows out, pinned or not", () => {
    const done = hide(hide(togglePin(NO_ARRANGEMENT, "/c"), "/c"), "/a");

    expect(topics(arrange(tracks, done))).toEqual(["/b", "/d"]);
    expect(hiddenCount(tracks, done)).toBe(2);
  });

  it("should pass over a pinned topic the source does not have", () => {
    expect(
      topics(
        arrange(tracks, { pinned: ["/gone", "/d"], hidden: [], values: {} }),
      ),
    ).toEqual(["/d", "/a", "/b", "/c"]);
  });

  it("should unpin a row pinned again", () => {
    const twice = togglePin(togglePin(NO_ARRANGEMENT, "/c"), "/c");

    expect(twice.pinned).toEqual([]);
  });

  it("should show every hidden row again", () => {
    const done = showAll(hide(hide(NO_ARRANGEMENT, "/a"), "/b"));

    expect(topics(arrange(tracks, done))).toHaveLength(4);
  });
});

describe("setValue", () => {
  it("should choose a track's value, and choose none again", () => {
    const chosen = setValue(NO_ARRANGEMENT, "/odom", "/odom.twist.linear.x");

    expect(chosen.values).toEqual({ "/odom": "/odom.twist.linear.x" });
    expect(setValue(chosen, "/odom", null).values).toEqual({});
  });
});

describe("moveSelection", () => {
  const order = ["/a", "/b", "/c"];

  it("should move down and up one row, stopping at the ends", () => {
    expect(moveSelection(order, "/a", "ArrowDown")).toBe("/b");
    expect(moveSelection(order, "/c", "ArrowDown")).toBe("/c");
    expect(moveSelection(order, "/b", "ArrowUp")).toBe("/a");
    expect(moveSelection(order, "/a", "ArrowUp")).toBe("/a");
  });

  it("should start at the first row when none is selected", () => {
    expect(moveSelection(order, null, "ArrowDown")).toBe("/a");
    expect(moveSelection(order, null, "ArrowUp")).toBe("/a");
  });

  it("should go to the first and last rows with Home and End", () => {
    expect(moveSelection(order, "/b", "Home")).toBe("/a");
    expect(moveSelection(order, "/b", "End")).toBe("/c");
  });

  it("should do nothing for another key, or with no rows", () => {
    expect(moveSelection(order, "/b", "x")).toBeNull();
    expect(moveSelection([], null, "ArrowDown")).toBeNull();
  });
});

describe("keeping arrangements", () => {
  it("should read back what was written, per source", () => {
    const one = {
      pinned: ["/a"],
      hidden: ["/b"],
      values: { "/odom": "/odom.twist.linear.x" },
    };
    const kept = writeArrangement(
      writeArrangement(null, "one.mcap", one),
      "ws://two",
      { pinned: [], hidden: ["/x"], values: {} },
    );

    expect(readArrangement(kept, "one.mcap")).toEqual(one);
    expect(readArrangement(kept, "ws://two").hidden).toEqual(["/x"]);
    expect(readArrangement(kept, "three")).toEqual(NO_ARRANGEMENT);
  });

  it("should read nothing from what is not JSON or not an arrangement", () => {
    expect(readArrangement("{", "a")).toEqual(NO_ARRANGEMENT);
    expect(
      readArrangement(JSON.stringify({ a: { pinned: [1, "/x"] } }), "a"),
    ).toEqual({ pinned: ["/x"], hidden: [], values: {} });
  });

  it("should forget a source with nothing done to it", () => {
    const kept = writeArrangement(
      writeArrangement(null, "a", { pinned: ["/x"], hidden: [], values: {} }),
      "a",
      NO_ARRANGEMENT,
    );

    expect(JSON.parse(kept)).toEqual({});
  });

  it("should keep only the sources changed most recently", () => {
    let kept: string | null = null;
    for (let i = 0; i <= MOST_KEPT; i++)
      kept = writeArrangement(kept, `s${i}`, {
        pinned: ["/a"],
        hidden: [],
        values: {},
      });

    const all = JSON.parse(kept ?? "{}");
    expect(Object.keys(all)).toHaveLength(MOST_KEPT);
    expect(all.s0).toBeUndefined();
    expect(all[`s${MOST_KEPT}`]).toBeDefined();
  });
});
