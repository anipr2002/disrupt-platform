import { describe, expect, it } from "vitest";
import { envelopeOf, extentOfEnvelope, valueFor } from "./envelope";

const asked = { startMs: 0, endMs: 100, columns: 4 };
const view = { startMs: 0, spanMs: 100 };
const list = (a: Float32Array) =>
  [...a].map((v) => (Number.isNaN(v) ? null : v));

describe("valueFor", () => {
  const plotted = [
    { path: "/odom.twist.linear.x", color: "#e2701f" },
    { path: "/odom.pose.position.x", color: "#2390d8" },
  ];

  it("should show the first path of its topic a Plot draws, in the Plot's colour", () => {
    expect(valueFor("/odom", undefined, plotted)).toEqual(plotted[0]);
    expect(valueFor("/imu", undefined, plotted)).toBeNull();
  });

  it("should show the value chosen from its menu before what is plotted", () => {
    expect(valueFor("/odom", "/odom.pose.position.x", plotted)).toEqual(
      plotted[1],
    );
    expect(valueFor("/imu", "/imu.linear_acceleration.z", plotted)?.color).toBe(
      "#6d74f2",
    );
  });
});

describe("envelopeOf", () => {
  it("should give each pixel the least and greatest of the buckets it covers", () => {
    const series = {
      signalId: 1,
      form: "buckets" as const,
      pairs: new Float32Array([0, 1, -2, 3, 5, 5, 1, 2]),
    };

    const two = envelopeOf(series, asked, view, 2);

    expect(list(two.min)).toEqual([-2, 1]);
    expect(list(two.max)).toEqual([3, 5]);
  });

  it("should leave an empty or interrupted bucket unknown", () => {
    const series = {
      signalId: 1,
      form: "buckets" as const,
      pairs: new Float32Array([
        Number.NaN,
        Number.NaN,
        Number.POSITIVE_INFINITY,
        Number.NEGATIVE_INFINITY,
        1,
        1,
        2,
        2,
      ]),
    };

    const four = envelopeOf(series, asked, view, 4);

    expect(list(four.min)).toEqual([null, null, 1, 2]);
  });

  it("should follow the line between the samples of a thin signal", () => {
    // Samples at an eighth (value 0) and seven eighths (value 6) of the window.
    const series = {
      signalId: 1,
      form: "points" as const,
      pairs: new Float32Array([0.125, 0, 0.875, 6]),
    };

    const eight = envelopeOf(series, asked, view, 8);

    expect(list(eight.min)).toEqual([null, 0, 1, 2, 3, 4, 5, 6]);
    expect(list(eight.max)).toEqual([null, 1, 2, 3, 4, 5, 6, 6]);
  });

  it("should place the window asked for under a view that has moved", () => {
    const series = {
      signalId: 1,
      form: "buckets" as const,
      pairs: new Float32Array([1, 1, 2, 2, 3, 3, 4, 4]),
    };

    // The view shows the last half of what was asked.
    const two = envelopeOf(series, asked, { startMs: 50, spanMs: 50 }, 2);

    expect(list(two.min)).toEqual([3, 4]);
  });
});

describe("extentOfEnvelope", () => {
  it("should be the least and greatest known, or null for none", () => {
    expect(
      extentOfEnvelope({
        min: new Float32Array([Number.NaN, -1, 2]),
        max: new Float32Array([Number.NaN, 4, 3]),
      }),
    ).toEqual({ lo: -1, hi: 4 });
    expect(
      extentOfEnvelope({
        min: new Float32Array([Number.NaN]),
        max: new Float32Array([Number.NaN]),
      }),
    ).toBeNull();
  });
});
