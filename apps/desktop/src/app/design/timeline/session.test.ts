import { describe, expect, it } from "vitest";
import { gapsBetween, overlaps } from "./clips";
import {
  DISCONNECTED_STRETCH,
  FRONT_DROPOUT,
  HELD_BACK_STRETCH,
  type MockRow,
  makeSession,
} from "./session";

const session = makeSession();
const row = (id: string): MockRow => {
  const found = session.rows.find((r) => r.id === id);
  if (!found) throw new Error(`no row ${id}`);
  return found;
};

describe("the made-up session", () => {
  it("should be the same on every load", () => {
    const again = makeSession();
    const times = row("a:/odom").data?.times;
    const againTimes = again.rows.find((r) => r.id === "a:/odom")?.data?.times;
    expect(againTimes).toEqual(times);
  });

  it("should show the front camera's dropout as a gap that covers it exactly", () => {
    const data = row("a:/camera/front/image_raw").data;
    if (!data) throw new Error("no data");
    const gap = gapsBetween(data.clips).find((g) => overlaps(g, FRONT_DROPOUT));
    if (!gap) throw new Error("no gap at the dropout");
    // The gap runs from the last picture before the dropout to the first after it,
    // so it holds the dropout and less than one period more at each end.
    expect(gap.startMs).toBeLessThanOrEqual(FRONT_DROPOUT.startMs);
    expect(FRONT_DROPOUT.startMs - gap.startMs).toBeLessThan(50);
    expect(gap.endMs).toBeGreaterThanOrEqual(FRONT_DROPOUT.endMs);
    expect(gap.endMs - FRONT_DROPOUT.endMs).toBeLessThan(50);
  });

  it("should break every track of the first run where it had no connection", () => {
    const tracks = session.rows.filter((r) => r.recording === "a" && r.data);
    expect(tracks.length).toBeGreaterThanOrEqual(11);
    for (const track of tracks) {
      const clips = track.data?.clips ?? [];
      const across = clips.some(
        (clip) =>
          clip.startMs < DISCONNECTED_STRETCH.startMs &&
          clip.endMs > DISCONNECTED_STRETCH.endMs,
      );
      expect(across, track.id).toBe(false);
    }
  });

  it("should thin the front camera where the bridge was held back, leaving gaps", () => {
    const data = row("a:/camera/front/image_raw").data;
    const gaps = gapsBetween(data?.clips ?? []).filter((g) =>
      overlaps(g, HELD_BACK_STRETCH),
    );
    expect(gaps.length).toBeGreaterThan(0);
  });

  it("should give the second run no gaps, so only its offset differs", () => {
    for (const id of [
      "b:/camera/front/image_raw",
      "b:/odom",
      "b:/joint_states",
    ]) {
      expect(row(id).data?.clips, id).toHaveLength(1);
    }
  });

  it("should put the second run's stall where the first's is once slid by its offset", () => {
    const peakAt = (id: string) => {
      const data = row(id).data;
      if (!data?.values) throw new Error("no values");
      let best = 0;
      for (let i = 1; i < data.values.length; i++) {
        if (data.values[i] > data.values[best]) best = i;
      }
      return data.times[best];
    };
    const a = peakAt("a:/joint_states");
    const b = peakAt("b:/joint_states") + session.offsetMs;
    expect(Math.abs(a - b)).toBeLessThan(60);
  });

  it("should keep every track's messages in order", () => {
    for (const track of session.rows) {
      const times = track.data?.times ?? [];
      for (let i = 1; i < times.length; i++) {
        if (times[i] < times[i - 1])
          throw new Error(`${track.id} out of order`);
      }
    }
  });
});
