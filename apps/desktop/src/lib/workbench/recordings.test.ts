import { describe, expect, it } from "vitest";
import type { RecordingFile } from "@/lib/datalink/client";
import {
  canPlay,
  defaultRecordingName,
  durationText,
  elapsedText,
  recordingDays,
  recordingDetail,
  recordingTimeTitle,
  recordingTitle,
  sizeText,
  whenText,
} from "./recordings";

const S = 1_000_000_000n;
/** 17 Nov 2026, 14:05:09 UTC. */
const AT = 1_794_924_309n * S;

function file(overrides: Partial<RecordingFile> = {}): RecordingFile {
  return {
    file: "auto/x.mcap",
    name: "x",
    kept: false,
    machine: "bench:8080",
    t0Ns: AT,
    t1Ns: AT + 65n * S,
    bytes: 48_200_000,
    writing: false,
    problem: null,
    episodes: [],
    ...overrides,
  };
}

describe("durationText", () => {
  it("gives seconds alone under a minute", () => {
    expect(durationText(42n * S)).toBe("42 s");
  });

  it("gives minutes and two-digit seconds under an hour", () => {
    expect(durationText(245n * S)).toBe("4 min 05 s");
  });

  it("gives hours, minutes and seconds past an hour", () => {
    expect(durationText(3729n * S)).toBe("1 h 02 min 09 s");
  });

  it("drops a part of a second rather than rounding up", () => {
    expect(durationText(59n * S + 999_999_999n)).toBe("59 s");
  });
});

describe("sizeText", () => {
  it("gives bytes whole", () => {
    expect(sizeText(512)).toBe("512 B");
  });

  it("gives three figures in decimal units", () => {
    expect([sizeText(48_200_000), sizeText(1_300_000_000)]).toEqual([
      "48.2 MB",
      "1.30 GB",
    ]);
  });
});

describe("elapsedText", () => {
  const started = 1_000n * S;
  const ms = (s: number) => (1_000 + s) * 1000;

  it("counts hours, minutes and seconds", () => {
    expect(elapsedText(started, ms(3723))).toBe("1:02:03");
  });

  it("shows no hours as a zero", () => {
    expect(elapsedText(started, ms(42))).toBe("0:00:42");
  });

  it("keeps the same width from the first second to past an hour", () => {
    expect(
      new Set(
        [0, 59, 600, 3599, 3600].map((s) => elapsedText(started, ms(s)).length),
      ),
    ).toEqual(new Set([7]));
  });

  it("never counts below zero when the clocks disagree", () => {
    expect(elapsedText(started, ms(-5))).toBe("0:00:00");
  });
});

describe("whenText", () => {
  it("gives the day, month and time to the second", () => {
    expect(whenText(AT, "UTC")).toBe("17 Nov, 14:05:09");
  });
});

describe("recordingTitle", () => {
  it("calls a kept recording by its name", () => {
    expect(recordingTitle(file({ kept: true, name: "arm test" }), "UTC")).toBe(
      "arm test",
    );
  });

  it("calls one made on its own by when it started", () => {
    expect(recordingTitle(file(), "UTC")).toBe("17 Nov, 14:05:09");
  });

  it("falls back to the file's name while the start is unknown", () => {
    expect(recordingTitle(file({ t0Ns: null, name: "now" }), "UTC")).toBe(
      "now",
    );
  });
});

describe("recordingDetail", () => {
  it("says how long, how big and which machine", () => {
    expect(recordingDetail(file())).toBe("1 min 05 s · 48.2 MB · bench:8080");
  });

  it("says a recording is still being made", () => {
    expect(recordingDetail(file({ writing: true, bytes: 2_000 }))).toBe(
      "Recording now",
    );
  });
});

describe("canPlay", () => {
  it("plays a finished recording", () => {
    expect(canPlay(file())).toBe(true);
  });

  it("does not play one still being written", () => {
    expect(canPlay(file({ writing: true }))).toBe(false);
  });

  it("does not play one that cannot be read", () => {
    expect(canPlay(file({ problem: "not finished" }))).toBe(false);
  });
});

describe("defaultRecordingName", () => {
  it("names a recording by when it started", () => {
    expect(defaultRecordingName(Number(AT / 1_000_000n), "UTC")).toBe(
      "Recording 17 Nov, 14:05",
    );
  });
});

describe("recordingDays", () => {
  const MS = Number(AT / 1_000_000n);
  const DAY = 86_400n * S;

  it("should group recordings by the day they began, with each day's count and size", () => {
    const days = recordingDays(
      [
        file({ file: "a", t0Ns: AT + 60n * S, bytes: 1_000_000 }),
        file({ file: "b", t0Ns: AT, bytes: 2_000_000 }),
        file({ file: "c", t0Ns: AT - DAY, bytes: 500_000 }),
        file({ file: "d", t0Ns: AT - 12n * DAY }),
      ],
      MS + 3_600_000,
      "UTC",
    );
    expect(days.map((d) => d.label)).toEqual(["Today", "Yesterday", "5 Nov"]);
    expect(days[0].files.map((f) => f.file)).toEqual(["a", "b"]);
    expect(days[0].summary).toBe("2 recordings · 3.00 MB");
    expect(days[1].summary).toBe("1 recording · 500 kB");
  });

  it("should give the year of a day in another year", () => {
    const days = recordingDays([file({ t0Ns: AT - 365n * DAY })], MS, "UTC");
    expect(days[0].label).toBe("17 Nov 2025");
  });

  it("should put one being written with the newest day, or alone when it comes first", () => {
    const writing = file({ file: "w", t0Ns: null, writing: true });
    expect(
      recordingDays([writing, file()], MS, "UTC").map((d) => d.label),
    ).toEqual(["Now", "Today"]);
    expect(
      recordingDays([file(), writing], MS, "UTC")[0].files.map((f) => f.file),
    ).toEqual(["auto/x.mcap", "w"]);
  });
});

describe("recordingTimeTitle", () => {
  it("should call one made on its own by the time it began", () => {
    expect(recordingTimeTitle(file(), "UTC")).toBe("14:05:09");
  });

  it("should call a kept one by its name", () => {
    expect(recordingTimeTitle(file({ kept: true, name: "grasp" }), "UTC")).toBe(
      "grasp",
    );
  });
});
