import { afterEach, describe, expect, it, vi } from "vitest";
import type { Dropped } from "@/panels/describe";
import { followTopicDrags, startTopicDrag } from "./topic-drag";

const press = (button: number) => ({ button }) as PointerEvent;
const odom: Dropped = { topic: "/odom", schema: "nav_msgs/msg/Odometry" };

let stop: (() => void) | null = null;
afterEach(() => {
  stop?.();
  stop = null;
});

describe("startTopicDrag", () => {
  it("should hand a press of the main button to the dashboard shown, with what is dragged", () => {
    const follow = vi.fn();
    stop = followTopicDrags(follow);
    const event = press(0);

    startTopicDrag(event, odom);

    expect(follow).toHaveBeenCalledWith(event, odom);
  });

  it("should leave a press of another button alone", () => {
    const follow = vi.fn();
    stop = followTopicDrags(follow);

    startTopicDrag(press(2), odom);

    expect(follow).not.toHaveBeenCalled();
  });

  it("should do nothing where no dashboard is shown", () => {
    expect(() => startTopicDrag(press(0), odom)).not.toThrow();
  });

  it("should hand drags to the dashboard that followed last, until it stops", () => {
    const earlier = vi.fn();
    const later = vi.fn();
    const stopEarlier = followTopicDrags(earlier);
    const stopLater = followTopicDrags(later);

    stopEarlier();
    startTopicDrag(press(0), odom);
    stopLater();
    startTopicDrag(press(0), odom);

    expect(earlier).not.toHaveBeenCalled();
    expect(later).toHaveBeenCalledTimes(1);
  });
});
