import { describe, expect, it } from "vitest";
import {
  clickKey,
  DEFAULT_PUBLISH,
  groundPoint,
  inFixed,
  measured,
  orientationAlong,
  type Pose7,
  publication,
  publishOf,
  schemaFor,
  stampOf,
} from "./click";

const IDENTITY: Pose7 = [0, 0, 0, 0, 0, 0, 1];
/** A display frame 2 m along x and turned a quarter about z. */
const TURNED: Pose7 = [2, 0, 0, 0, 0, Math.SQRT1_2, Math.SQRT1_2];

const close = (a: readonly number[], b: readonly number[]) => {
  expect(a).toHaveLength(b.length);
  for (const [i, v] of a.entries()) expect(v).toBeCloseTo(b[i], 9);
};

describe("groundPoint", () => {
  it("meets the ground where a ray from above comes down", () => {
    close(groundPoint([1, 2, 5], [0, 0, -1], IDENTITY) ?? [], [1, 2, 0]);
    close(groundPoint([0, 0, 4], [1, 0, -2], IDENTITY) ?? [], [2, 0, 0]);
  });

  it("gives the point in the display frame's own coordinates", () => {
    // A quarter turn about z takes its x to the fixed y, so fixed (2, 1) is its (1, 0).
    close(groundPoint([2, 1, 3], [0, 0, -1], TURNED) ?? [], [1, 0, 0]);
  });

  it("finds nothing along the ground or away from it", () => {
    expect(groundPoint([0, 0, 1], [1, 0, 0], IDENTITY)).toBeNull();
    expect(groundPoint([0, 0, 1], [0, 0, 1], IDENTITY)).toBeNull();
  });
});

describe("inFixed", () => {
  it("places a point of the display frame back in the fixed frame", () => {
    close(inFixed([1, 0, 0], TURNED), [2, 1, 0]);
  });
});

describe("orientationAlong", () => {
  it("points x from the first point to the second", () => {
    close(orientationAlong([0, 0, 0], [3, 0, 0]), [0, 0, 0, 1]);
    close(orientationAlong([1, 1, 0], [1, 5, 0]), [
      0,
      0,
      Math.SQRT1_2,
      Math.SQRT1_2,
    ]);
  });

  it("turns half about y for straight back, and not at all where they meet", () => {
    close(orientationAlong([0, 0, 0], [-1, 0, 0]), [0, 1, 0, 0]);
    close(orientationAlong([1, 1, 0], [1, 1, 0]), [0, 0, 0, 1]);
  });
});

describe("measured", () => {
  it("gives the straight distance and the run along each axis", () => {
    expect(measured([1, 2, 0], [4, 6, 0])).toEqual({
      distance: 5,
      x: 3,
      y: 4,
      z: 0,
    });
  });
});

describe("publication", () => {
  const at = 1_700_000_000_250;

  it("publishes a point on the ground at the first click, on pointTopic", () => {
    const made = publication(DEFAULT_PUBLISH, "map", at, [1, 2, 0.3], null);
    expect(made).toEqual({
      topic: "/clicked_point",
      type: "PointStamped",
      message: {
        header: {
          stamp: { sec: 1_700_000_000, nsec: 250_000_000 },
          frame_id: "map",
        },
        point: { x: 1, y: 2, z: 0 },
      },
    });
  });

  it("publishes a pose at the first click turned toward the second, on poseTopic", () => {
    const made = publication(
      { ...DEFAULT_PUBLISH, type: "pose" },
      "odom",
      at,
      [1, 1, 0],
      [1, 5, 0],
    );
    expect(made.topic).toBe("/move_base_simple/goal");
    expect(made.type).toBe("PoseStamped");
    const { pose } = made.message as {
      pose: { position: unknown; orientation: { z: number; w: number } };
    };
    expect(pose.position).toEqual({ x: 1, y: 1, z: 0 });
    expect(pose.orientation.z).toBeCloseTo(Math.SQRT1_2, 9);
    expect(pose.orientation.w).toBeCloseTo(Math.SQRT1_2, 9);
  });

  it("publishes a pose estimate with the deviations squared, as Foxglove does", () => {
    const made = publication(
      {
        ...DEFAULT_PUBLISH,
        type: "pose_estimate",
        poseEstimateXDeviation: 0.5,
        poseEstimateYDeviation: 0.25,
        poseEstimateThetaDeviation: 0.1,
      },
      "map",
      at,
      [0, 0, 0],
      [1, 0, 0],
    );
    expect(made.topic).toBe("/initialpose");
    expect(made.type).toBe("PoseWithCovarianceStamped");
    const { covariance } = (made.message as { pose: { covariance: number[] } })
      .pose;
    expect(covariance).toHaveLength(36);
    expect(covariance[0]).toBeCloseTo(0.25, 12);
    expect(covariance[7]).toBeCloseTo(0.0625, 12);
    expect(covariance[35]).toBeCloseTo(0.01, 12);
    expect(covariance.filter((v) => v !== 0)).toHaveLength(3);
  });
});

describe("publishOf", () => {
  it("fills Foxglove's defaults where a layout leaves them out", () => {
    expect(publishOf(undefined)).toEqual(DEFAULT_PUBLISH);
    expect(publishOf({ type: "pose", pointTopic: "/p" })).toEqual({
      ...DEFAULT_PUBLISH,
      type: "pose",
      pointTopic: "/p",
    });
  });

  it("refuses a type Foxglove does not have", () => {
    expect(publishOf({ type: "cloud" }).type).toBe("point");
  });
});

describe("schemaFor", () => {
  it("names ROS 2's types where the source's carry /msg/", () => {
    expect(
      schemaFor("PointStamped", [{ schemaName: "tf2_msgs/msg/TFMessage" }]),
    ).toBe("geometry_msgs/msg/PointStamped");
    expect(schemaFor("PoseStamped", [{ schemaName: "tf/tfMessage" }])).toBe(
      "geometry_msgs/PoseStamped",
    );
  });
});

describe("stampOf", () => {
  it("splits milliseconds into seconds and nanoseconds", () => {
    expect(stampOf(1500)).toEqual({ sec: 1, nsec: 500_000_000 });
  });
});

describe("clickKey", () => {
  const press = (key: string, over = {}) => ({
    key,
    altKey: false,
    ctrlKey: false,
    metaKey: false,
    ...over,
  });

  it("measures with M, publishes with P and lets go with Escape", () => {
    expect(clickKey(press("m"))).toBe("measure");
    expect(clickKey(press("M"))).toBe("measure");
    expect(clickKey(press("p"))).toBe("publish");
    expect(clickKey(press("Escape"))).toBe("escape");
  });

  it("leaves letters held with Command, Control or Alt to the app", () => {
    expect(clickKey(press("m", { metaKey: true }))).toBeNull();
    expect(clickKey(press("p", { ctrlKey: true }))).toBeNull();
  });
});
