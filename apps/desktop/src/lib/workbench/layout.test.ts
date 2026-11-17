import { describe, expect, it } from "vitest";
import {
  addPlot,
  defaultLayout,
  type Layout,
  movePlot,
  parseLayout,
  removePlot,
  removeSignal,
  serializeLayout,
  setActive,
  setRange,
  showSignal,
  toggleSignal,
} from "./layout";
import { MAX_SIGNALS_PER_PLOT } from "./palette";

const names = (layout: Layout) =>
  layout.plots.map((plot) => plot.signals.map((signal) => signal.name));
const ids = (layout: Layout) => layout.plots.map((plot) => plot.id);

/** Plots "a", "b" and "c", holding one signal each; "a" is active. */
function three(): Layout {
  return {
    active: "a",
    plots: ["a", "b", "c"].map((id) => ({
      id,
      signals: [{ name: `signal/${id}`, slot: 0 }],
      range: { mode: "auto" },
    })),
  };
}

describe("defaultLayout", () => {
  it("gives the first four signals a plot each", () => {
    const layout = defaultLayout(["s0", "s1", "s2", "s3", "s4", "s5"]);

    expect(names(layout)).toEqual([["s0"], ["s1"], ["s2"], ["s3"]]);
  });

  it("makes the first plot the active one", () => {
    const layout = defaultLayout(["s0", "s1"]);

    expect(layout.active).toBe(layout.plots[0].id);
  });

  it("has no plots and nothing active when there are no signals", () => {
    expect(defaultLayout([])).toEqual({ plots: [], active: null });
  });

  it("gives every plot a different id", () => {
    const layout = defaultLayout(["s0", "s1", "s2", "s3"]);

    expect(new Set(ids(layout)).size).toBe(4);
  });
});

describe("addPlot", () => {
  it("adds an empty plot at the end and makes it active", () => {
    const layout = addPlot(three(), "d");

    expect({ ids: ids(layout), active: layout.active }).toEqual({
      ids: ["a", "b", "c", "d"],
      active: "d",
    });
  });

  it("starts the new plot with an automatic range", () => {
    expect(addPlot(three(), "d").plots[3].range).toEqual({ mode: "auto" });
  });
});

describe("removePlot", () => {
  it("removes the plot", () => {
    expect(ids(removePlot(three(), "b"))).toEqual(["a", "c"]);
  });

  it("makes the next plot active when the active one is removed", () => {
    expect(removePlot(three(), "a").active).toBe("b");
  });

  it("makes the previous plot active when the last one was active and is removed", () => {
    const layout = removePlot(setActive(three(), "c"), "c");

    expect(layout.active).toBe("b");
  });

  it("leaves the active plot alone when another is removed", () => {
    expect(removePlot(three(), "c").active).toBe("a");
  });

  it("leaves nothing active when the only plot is removed", () => {
    const layout = removePlot(addPlot({ plots: [], active: null }, "x"), "x");

    expect(layout).toEqual({ plots: [], active: null });
  });
});

describe("movePlot", () => {
  it("moves a plot up", () => {
    expect(ids(movePlot(three(), "b", -1))).toEqual(["b", "a", "c"]);
  });

  it("moves a plot down", () => {
    expect(ids(movePlot(three(), "b", 1))).toEqual(["a", "c", "b"]);
  });

  it("leaves the first plot where it is when moved up", () => {
    expect(ids(movePlot(three(), "a", -1))).toEqual(["a", "b", "c"]);
  });

  it("leaves the last plot where it is when moved down", () => {
    expect(ids(movePlot(three(), "c", 1))).toEqual(["a", "b", "c"]);
  });
});

describe("setActive", () => {
  it("makes the named plot active", () => {
    expect(setActive(three(), "c").active).toBe("c");
  });

  it("ignores a plot that does not exist", () => {
    expect(setActive(three(), "nope").active).toBe("a");
  });
});

describe("showSignal", () => {
  it("leaves the arrangement alone when a plot already holds the signal", () => {
    const before = three();

    expect(showSignal(before, "signal/b", "new")).toBe(before);
  });

  it("gives a signal no plot holds a plot of its own at the top", () => {
    const layout = showSignal(three(), "extra", "new");

    expect(names(layout)).toEqual([["extra"], ...names(three())]);
  });

  it("makes the new plot the active one", () => {
    const layout = showSignal(three(), "extra", "new");

    expect([layout.active, layout.plots[0].id]).toEqual(["new", "new"]);
  });

  it("makes the first plot of an arrangement with none", () => {
    const layout = showSignal({ plots: [], active: null }, "extra", "new");

    expect(names(layout)).toEqual([["extra"]]);
  });
});

describe("toggleSignal", () => {
  it("adds a signal to the active plot", () => {
    const layout = toggleSignal(three(), "extra", "new");

    expect(names(layout)[0]).toEqual(["signal/a", "extra"]);
  });

  it("gives the added signal the first colour not in use in that plot", () => {
    const layout = toggleSignal(three(), "extra", "new");

    expect(layout.plots[0].signals[1].slot).toBe(1);
  });

  it("removes a signal the active plot already holds", () => {
    const layout = toggleSignal(three(), "signal/a", "new");

    expect(names(layout)[0]).toEqual([]);
  });

  it("keeps the colours of the signals that stay when one is removed", () => {
    let layout = toggleSignal(three(), "second", "new");
    layout = toggleSignal(layout, "third", "new");

    layout = toggleSignal(layout, "second", "new");

    expect(layout.plots[0].signals).toEqual([
      { name: "signal/a", slot: 0 },
      { name: "third", slot: 2 },
    ]);
  });

  it("reuses a freed colour for the next signal added", () => {
    let layout = toggleSignal(three(), "second", "new");
    layout = toggleSignal(layout, "second", "new");

    layout = toggleSignal(layout, "other", "new");

    expect(layout.plots[0].signals[1]).toEqual({ name: "other", slot: 1 });
  });

  it("never gives two signals in a plot the same colour", () => {
    let layout = toggleSignal(three(), "second", "new");
    layout = toggleSignal(layout, "third", "new");
    layout = toggleSignal(layout, "second", "new");

    layout = toggleSignal(layout, "fourth", "new");

    const slots = layout.plots[0].signals.map((signal) => signal.slot);
    expect(new Set(slots).size).toBe(slots.length);
  });

  it("does not add a signal to a plot that is full", () => {
    let layout = three();
    for (let i = 1; i < MAX_SIGNALS_PER_PLOT; i++) {
      layout = toggleSignal(layout, `more/${i}`, "new");
    }

    const full = toggleSignal(layout, "one too many", "new");

    expect(full.plots[0].signals).toHaveLength(MAX_SIGNALS_PER_PLOT);
  });

  it("makes a first plot for the signal when there are none", () => {
    const layout = toggleSignal({ plots: [], active: null }, "first", "new");

    expect({ names: names(layout), active: layout.active }).toEqual({
      names: [["first"]],
      active: "new",
    });
  });

  it("leaves other plots untouched", () => {
    const layout = toggleSignal(three(), "extra", "new");

    expect(names(layout).slice(1)).toEqual([["signal/b"], ["signal/c"]]);
  });
});

describe("removeSignal", () => {
  it("removes the signal from the named plot, active or not", () => {
    expect(names(removeSignal(three(), "b", "signal/b"))[1]).toEqual([]);
  });
});

describe("setRange", () => {
  it("fixes a plot's range", () => {
    const layout = setRange(three(), "b", { mode: "manual", lo: -1, hi: 4 });

    expect(layout.plots[1].range).toEqual({ mode: "manual", lo: -1, hi: 4 });
  });

  it("returns a plot to an automatic range", () => {
    const fixed = setRange(three(), "b", { mode: "manual", lo: -1, hi: 4 });

    expect(setRange(fixed, "b", { mode: "auto" }).plots[1].range).toEqual({
      mode: "auto",
    });
  });

  it.each([
    ["the top is not above the bottom", { lo: 2, hi: 2 }],
    ["the range is upside down", { lo: 5, hi: 1 }],
    ["a limit is not a number", { lo: Number.NaN, hi: 1 }],
    ["a limit is infinite", { lo: 0, hi: Number.POSITIVE_INFINITY }],
  ])("ignores a fixed range when %s", (_, limits) => {
    const layout = setRange(three(), "b", { mode: "manual", ...limits });

    expect(layout.plots[1].range).toEqual({ mode: "auto" });
  });
});

describe("parseLayout", () => {
  it("reads back what serializeLayout wrote", () => {
    const layout = setRange(three(), "b", { mode: "manual", lo: -1, hi: 4 });

    expect(parseLayout(serializeLayout(layout))).toEqual(layout);
  });

  it.each([
    ["nothing was saved", null],
    ["the text is not JSON", "{oops"],
    ["the JSON is not a layout", JSON.stringify({ plots: "many" })],
    [
      "a plot has no id",
      JSON.stringify({ plots: [{ signals: [] }], active: null }),
    ],
    [
      "a signal has no name",
      JSON.stringify({
        plots: [{ id: "a", signals: [{ slot: 0 }], range: { mode: "auto" } }],
        active: "a",
      }),
    ],
    [
      "a colour slot is out of range",
      JSON.stringify({
        plots: [
          {
            id: "a",
            signals: [{ name: "s", slot: 99 }],
            range: { mode: "auto" },
          },
        ],
        active: "a",
      }),
    ],
    [
      "a range is of a kind it does not know",
      JSON.stringify({
        plots: [{ id: "a", signals: [], range: { mode: "logarithmic" } }],
        active: "a",
      }),
    ],
    [
      "a fixed range is upside down",
      JSON.stringify({
        plots: [
          { id: "a", signals: [], range: { mode: "manual", lo: 3, hi: 1 } },
        ],
        active: "a",
      }),
    ],
  ])("returns null when %s", (_, text) => {
    expect(parseLayout(text)).toBeNull();
  });

  it("clears an active plot that is not among the plots", () => {
    const text = JSON.stringify({ ...three(), active: "gone" });

    expect(parseLayout(text)?.active).toBeNull();
  });
});
