import { describe, expect, it } from "vitest";
import type { MachineSampling } from "@/lib/datalink/client";
import { droppedWords, samplingWords } from "./sampling";

const sampling = (rest: Partial<MachineSampling> = {}): MachineSampling => ({
  service: "sampler",
  components: ["motor1", "enc1", "sensor1"],
  rateHz: 1000,
  dropped: 0,
  ...rest,
});

describe("samplingWords", () => {
  it("should say how often and which components, read and timed on the machine", () => {
    expect(samplingWords(sampling())).toBe(
      "Read on the machine 1,000 times a second, and timed there: motor1, enc1 and sensor1.",
    );
  });

  it("should name one component on its own", () => {
    expect(samplingWords(sampling({ components: ["enc1"] }))).toBe(
      "Read on the machine 1,000 times a second, and timed there: enc1.",
    );
  });

  it("should say nothing with no sampler", () => {
    expect(samplingWords(null)).toBeNull();
  });
});

describe("droppedWords", () => {
  it("should count the samples lost", () => {
    expect(droppedWords(sampling({ dropped: 1200 }))).toBe(
      "1,200 samples lost: this app fell behind.",
    );
  });

  it("should say one sample", () => {
    expect(droppedWords(sampling({ dropped: 1 }))).toBe(
      "1 sample lost: this app fell behind.",
    );
  });

  it("should say nothing when none were lost", () => {
    expect(droppedWords(sampling())).toBeNull();
  });
});
