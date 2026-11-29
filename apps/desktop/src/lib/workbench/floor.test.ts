import { describe, expect, it } from "vitest";
import { floorPanels, SAMPLE_DOWN, warningWords } from "./floor";
import type { MachineRow } from "./home";

const row = (more: Partial<MachineRow>): MachineRow => ({
  id: "10.0.0.5:8080",
  title: "10.0.0.5:8080",
  reach: "address",
  components: ["arm"],
  keyed: false,
  when: null,
  state: null,
  problem: null,
  up: null,
  ...more,
});

const DEMO = row({ id: "", title: "Demo signals", reach: "demo" });

describe("floorPanels", () => {
  it("shows the sample that is down, with its warning, when nothing is known", () => {
    expect(floorPanels([DEMO])).toEqual([SAMPLE_DOWN]);
    expect(SAMPLE_DOWN.warning).toBe("welder-2 is down");
    expect(SAMPLE_DOWN.sample).toBe(true);
  });

  it("leaves the demo off the floor", () => {
    expect(floorPanels([DEMO], { samples: [] })).toEqual([]);
  });

  it("says where each robot stands", () => {
    const states = floorPanels(
      [
        row({ id: "a", state: "connected" }),
        row({ id: "b", state: "connecting" }),
        row({ id: "c", up: true }),
        row({ id: "d", up: false }),
        row({ id: "e", reach: "config" }),
      ],
      { samples: [] },
    ).map((panel) => [panel.id, panel.state]);
    expect(states).toEqual([
      ["b", "connecting"],
      ["a", "connected"],
      ["c", "up"],
      ["d", "silent"],
      ["e", "unknown"],
    ]);
  });

  it("puts robots that are down first, then keeps the home screen's order", () => {
    const ids = floorPanels([
      row({ id: "x", up: true }),
      row({ id: "y", up: true }),
      row({ id: "z", state: "connected" }),
    ]).map((panel) => panel.id);
    expect(ids).toEqual([SAMPLE_DOWN.id, "z", "x", "y"]);
  });

  it("warns of the connected machine's failing parts", () => {
    const [panel] = floorPanels(
      [row({ title: "bench arm", state: "connected" })],
      { failing: "2 failing", samples: [] },
    );
    expect(panel?.warning).toBe("bench arm has 2 failing");
  });

  it("warns of a machine that is lost", () => {
    const [panel] = floorPanels(
      [row({ title: "rover", state: "reconnecting" })],
      { samples: [] },
    );
    expect(panel?.state).toBe("connecting");
    expect(panel?.warning).toBe("rover is lost, reconnecting");
  });

  it("gives a machine that is fine no warning", () => {
    const [panel] = floorPanels([row({ state: "connected" })], {
      samples: [],
    });
    expect(panel?.warning).toBeNull();
    expect(panel?.sample).toBe(false);
  });
});

describe("warningWords", () => {
  it("counts the panels with a warning", () => {
    expect(warningWords([])).toBeNull();
    expect(warningWords([SAMPLE_DOWN])).toBe("1 warning");
    expect(warningWords([SAMPLE_DOWN, SAMPLE_DOWN])).toBe("2 warnings");
  });
});
