import { describe, expect, it, vi } from "vitest";
import {
  askAbout,
  attach,
  MOST_SLICES,
  onAskAbout,
  type Slice,
  sliceBlock,
  sliceReading,
  splitSaid,
  unixSeconds,
  withSlices,
} from "./assistant-slice";

const slice = (over: Partial<Slice> = {}): Slice => ({
  source: "localhost:18080",
  t0Ns: 1_795_000_000_250_000_000n,
  t1Ns: 1_795_000_012_840_001_000n,
  from: "14:02:11.250",
  to: "14:02:23.840",
  duration: "12.590 s",
  readings: [
    {
      name: "motor1/position",
      unit: "rev",
      start: "0.12",
      end: "3.40",
      change: "+3.28",
      min: "0.10",
      max: "3.50",
      mean: "1.90",
      count: "1,234",
    },
  ],
  ...over,
});

describe("unixSeconds", () => {
  it("should write nanoseconds as Unix seconds to the microsecond, digit for digit", () => {
    expect(unixSeconds(1_795_000_012_840_001_000n)).toBe("1795000012.840001");
    expect(unixSeconds(1_795_000_000_000_000_000n)).toBe("1795000000.000000");
  });

  it("should round to the nearest microsecond", () => {
    expect(unixSeconds(1_795_000_000_000_000_499n)).toBe("1795000000.000000");
    expect(unixSeconds(1_795_000_000_000_000_500n)).toBe("1795000000.000001");
  });
});

describe("sliceBlock", () => {
  it("should give the exact ends as read takes them and what each signal did", () => {
    expect(sliceBlock(slice())).toBe(
      [
        '<slice source="localhost:18080" start="1795000000.250000" end="1795000012.840001" from="14:02:11.250" to="14:02:23.840" duration="12.590 s">',
        "`motor1/position` (rev): start 0.12, end 3.40, change +3.28, min 0.10, max 3.50, mean 1.90, 1,234 samples",
        "</slice>",
      ].join("\n"),
    );
  });

  it("should say a signal had no samples rather than leave its line empty", () => {
    const block = sliceBlock(
      slice({
        readings: [
          {
            name: "imu1/x",
            unit: null,
            start: "",
            end: "",
            change: "",
            min: "",
            max: "",
            mean: "",
            count: "",
          },
        ],
      }),
    );
    expect(block).toContain("`imu1/x`: no samples");
  });

  it("should say what each topic of a recording did over it", () => {
    const block = sliceBlock(
      slice({
        readings: [],
        tracks: [
          {
            topic: "/clock",
            schema: "rosgraph_msgs/Clock",
            count: 1540,
            rate: "100.0 Hz",
            quiet: "",
            worst: "",
          },
          {
            topic: "/rosout",
            schema: "rcl_interfaces/msg/Log",
            count: 1,
            rate: "0.1 Hz",
            quiet: "quiet once, 4.000 s in all",
            worst: "Warn",
          },
        ],
      }),
    );
    expect(block.split("\n").slice(1, 3)).toEqual([
      "`/clock` (rosgraph_msgs/Clock): 1,540 messages, 100.0 Hz",
      "`/rosout` (rcl_interfaces/msg/Log): 1 message, 0.1 Hz, quiet once, 4.000 s in all, worst log level Warn",
    ]);
  });
});

describe("sliceReading", () => {
  it("should take a measurement's numbers and leave out its direction", () => {
    expect(
      sliceReading("motor1/position", "rev", {
        start: "0.12",
        end: "3.40",
        change: "+3.28",
        min: "0.10",
        max: "3.50",
        mean: "1.90",
        count: "1,234",
        direction: "up",
      } as Parameters<typeof sliceReading>[2]),
    ).toEqual(slice().readings[0]);
  });

  it("should leave a signal not yet read, or with no unit, empty", () => {
    expect(sliceReading("imu1/x", "", null)).toEqual({
      name: "imu1/x",
      unit: null,
      start: "",
      end: "",
      change: "",
      min: "",
      max: "",
      mean: "",
      count: "",
    });
  });
});

describe("withSlices and splitSaid", () => {
  it("should send the question alone when nothing is attached", () => {
    expect(withSlices("Why did it stall?", [])).toBe("Why did it stall?");
    expect(splitSaid("Why did it stall?")).toEqual({
      slices: [],
      question: "Why did it stall?",
    });
  });

  it("should take back each slice sent and the question after them", () => {
    const said = withSlices("Why did it stall?", [
      slice(),
      slice({ source: 'run "a".mcap', from: "1.000", duration: "2.000 s" }),
    ]);
    expect(splitSaid(said)).toEqual({
      slices: [
        {
          source: "localhost:18080",
          from: "14:02:11.250",
          to: "14:02:23.840",
          duration: "12.590 s",
        },
        {
          source: 'run "a".mcap',
          from: "1.000",
          to: "14:02:23.840",
          duration: "2.000 s",
        },
      ],
      question: "Why did it stall?",
    });
  });

  it("should leave a question that only mentions a slice tag as it was", () => {
    const said = "What does <slice> mean here?";
    expect(splitSaid(said).question).toBe(said);
  });
});

describe("attach", () => {
  it("should add a stretch once however often it is handed over", () => {
    expect(attach([slice()], slice())).toHaveLength(1);
  });

  it("should keep only the newest few", () => {
    let slices: Slice[] = [];
    for (let i = 0; i < MOST_SLICES + 2; i++) {
      slices = attach(slices, slice({ t0Ns: BigInt(i) }));
    }
    expect(slices).toHaveLength(MOST_SLICES);
    expect(slices.at(-1)?.t0Ns).toBe(BigInt(MOST_SLICES + 1));
    expect(slices[0].t0Ns).toBe(2n);
  });
});

describe("askAbout", () => {
  it("should hand a slice to whatever takes them, and to nothing once it stopped", () => {
    const take = vi.fn();
    const stop = onAskAbout(take);
    expect(askAbout(slice())).toBe(true);
    expect(take).toHaveBeenCalledWith(slice());
    stop();
    expect(askAbout(slice())).toBe(false);
    expect(take).toHaveBeenCalledTimes(1);
  });
});
