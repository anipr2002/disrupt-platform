import { describe, expect, it } from "vitest";
import type { MessageNode } from "./bridge";
import {
  arrayOfMore,
  counted,
  EMPTY_TREE,
  keyOf,
  MOST_OPENED,
  openedFor,
  rowsOf,
  showMore,
  shownOf,
  toggle,
  valueText,
} from "./tree";

const num = (v: number): MessageNode => ({ t: "float", v });

const pose: MessageNode = {
  t: "message",
  fields: [
    [
      "header",
      {
        t: "message",
        fields: [
          [
            "stamp",
            {
              t: "message",
              fields: [
                ["sec", { t: "int", v: "1" }],
                ["nsec", { t: "int", v: "2" }],
              ],
            },
          ],
          ["frame_id", { t: "string", v: "map" }],
        ],
      },
    ],
    [
      "position",
      {
        t: "message",
        fields: [
          ["x", num(1)],
          ["y", num(0.1)],
        ],
      },
    ],
  ],
};

const scan: MessageNode = {
  t: "message",
  fields: [
    [
      "ranges",
      {
        t: "array",
        len: 720,
        items: Array.from({ length: 10 }, (_, i) => num(i)),
      },
    ],
    ["data", { t: "bytes", len: 6_220_800, items: Array(32).fill(7) }],
    ["empty", { t: "array", len: 0, items: [] }],
  ],
};

const labels = (message: MessageNode, state = EMPTY_TREE) =>
  rowsOf(message, state).map((row) => `${"  ".repeat(row.depth)}${row.label}`);

describe("rowsOf", () => {
  it("should unfold messages from the start, indenting each level", () => {
    expect(labels(pose)).toEqual([
      "header",
      "  stamp",
      "    sec",
      "    nsec",
      "  frame_id",
      "position",
      "  x",
      "  y",
    ]);
  });

  it("should write whole numbers as sent, floats shortest, text quoted", () => {
    const values = rowsOf(pose, EMPTY_TREE).map((row) => row.value);

    expect(values).toEqual(["", "", "1", "2", '"map"', "", "1", "0.1"]);
  });

  it("should fold arrays and bytes from the start, showing their length", () => {
    const rows = rowsOf(scan, EMPTY_TREE);

    expect(rows.map((r) => [r.label, r.value, r.foldable, r.open])).toEqual([
      ["ranges", "720 items", true, false],
      ["data", "6,220,800 bytes", true, false],
      ["empty", "0 items", false, false],
    ]);
  });

  it("should show an unfolded array's elements and a row to show more", () => {
    const state = toggle(EMPTY_TREE, keyOf(["ranges"]));

    const rows = rowsOf(scan, state);

    expect(rows[0].open).toBe(true);
    expect(rows.slice(1, 12).map((r) => r.label)).toEqual([
      ...Array.from({ length: 10 }, (_, i) => `[${i}]`),
      "",
    ]);
    expect(rows[11]).toMatchObject({
      kind: "more",
      value: "Show 100 more of 720",
      depth: 1,
    });
  });

  it("should show unfolded bytes sixteen to a row", () => {
    const state = toggle(EMPTY_TREE, keyOf(["data"]));

    const rows = rowsOf(scan, state).filter((r) => r.kind === "byte-row");

    expect(rows.map((r) => r.label)).toEqual(["[0–15]", "[16–31]"]);
    expect(rows[0].value).toBe(Array(16).fill(7).join(" "));
  });

  it("should hide what a folded message holds", () => {
    const state = toggle(EMPTY_TREE, keyOf(["header"]));

    expect(labels(pose, state)).toEqual(["header", "position", "  x", "  y"]);
  });

  it("should say when an array is opened as far as it goes", () => {
    const long: MessageNode = {
      t: "message",
      fields: [
        [
          "points",
          {
            t: "array",
            len: 5000,
            items: Array.from({ length: MOST_OPENED }, (_, i) => num(i)),
          },
        ],
      ],
    };

    const rows = rowsOf(long, toggle(EMPTY_TREE, keyOf(["points"])));

    expect(rows.at(-1)?.value).toBe("1,000 of 5,000 shown");
  });
});

describe("toggle", () => {
  it("should fold and unfold again", () => {
    const key = keyOf(["header"]);

    expect(toggle(toggle(EMPTY_TREE, key), key).toggled.size).toBe(0);
  });
});

describe("showMore", () => {
  it("should ask for a hundred more, up to the most", () => {
    const once = showMore(EMPTY_TREE, ["ranges"], 10);
    const most = showMore(EMPTY_TREE, ["ranges"], 990);

    expect(openedFor(once)).toEqual([{ path: ["ranges"], count: 110 }]);
    expect(openedFor(most)).toEqual([{ path: ["ranges"], count: MOST_OPENED }]);
  });
});

describe("shownOf and arrayOfMore", () => {
  it("should find the array a more row belongs to and how much of it is shown", () => {
    const rows = rowsOf(scan, toggle(EMPTY_TREE, keyOf(["ranges"])));
    const more = rows.find((r) => r.kind === "more");
    if (!more) throw new Error("no more row");

    expect(arrayOfMore(more)).toEqual(["ranges"]);
    expect(shownOf(scan, arrayOfMore(more))).toBe(10);
    expect(shownOf(scan, ["nowhere"])).toBe(0);
  });
});

describe("valueText", () => {
  it("should name numbers JSON cannot hold and say how long cut text was", () => {
    expect(valueText({ t: "float", v: "NaN" })).toBe("NaN");
    // As the engine names them, which is how JavaScript and Foxglove write them.
    expect(valueText({ t: "float", v: "Infinity" })).toBe("Infinity");
    expect(valueText({ t: "float", v: "-Infinity" })).toBe("-Infinity");
    expect(valueText({ t: "string", v: "ab", len: 1200 })).toBe(
      '"ab"… (1,200 characters)',
    );
    expect(valueText({ t: "null" })).toBe("null");
    expect(valueText({ t: "bool", v: false })).toBe("false");
  });
});

describe("counted", () => {
  it("should say one item and many items", () => {
    expect(counted(1, "item", "items")).toBe("1 item");
    expect(counted(12000, "item", "items")).toBe("12,000 items");
  });
});
