import { describe, expect, it } from "vitest";
import type { RecordingStatus } from "@/lib/datalink/client";
import { recordingKey } from "./use-recordings";

const idle: RecordingStatus = {
  folder: "/r",
  auto: null,
  named: null,
  problem: null,
  episode: null,
};

const active = (file: string) => ({
  file,
  name: "",
  machine: "bench:8080",
  startedNs: 5n,
});

describe("recordingKey", () => {
  it("is the same for two answers that show the same", () => {
    expect(recordingKey({ ...idle, auto: active("auto/a.mcap") })).toBe(
      recordingKey({ ...idle, auto: active("auto/a.mcap") }),
    );
  });

  it("changes when an episode begins", () => {
    expect(
      recordingKey({
        ...idle,
        episode: {
          episode: 4,
          name: "Episode 4",
          machine: "bench:8080",
          startedNs: 5n,
        },
      }),
    ).not.toBe(recordingKey(idle));
  });

  it("changes when a recording by hand starts", () => {
    expect(recordingKey({ ...idle, named: active("kept/run.mcap") })).not.toBe(
      recordingKey(idle),
    );
  });

  it("changes when the recording made on its own moves to a new file", () => {
    expect(recordingKey({ ...idle, auto: active("auto/b.mcap") })).not.toBe(
      recordingKey({ ...idle, auto: active("auto/a.mcap") }),
    );
  });

  it("changes when recording runs into a problem", () => {
    expect(recordingKey({ ...idle, problem: "disk full" })).not.toBe(
      recordingKey(idle),
    );
  });
});
