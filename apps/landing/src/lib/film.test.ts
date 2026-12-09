import { describe, expect, it } from "vitest";
import {
  backdropAt,
  FILM_STARTS_AT_S,
  type FilmLayout,
  filmAt,
  filmState,
  frameTransform,
  heldTo,
  LOOP_KEYFRAME_S,
  loaderFill,
  onceStepAt,
  RANGE,
  recordingAt,
  smooth,
  trackHeight,
  trackX,
} from "./film";

const LAYOUT: FilmLayout = {
  trackTop: 400,
  viewport: { width: 1440, height: 800 },
  frame: { width: 1312, height: 820 },
  growPx: 400,
  stepPx: 640,
  steps: 4,
};

describe("trackX", () => {
  it("should place the recording's start where the film's tracks begin", () => {
    expect(trackX(0)).toBe(519);
  });

  it("should place the playhead the film shows at 6.090 s under it", () => {
    // Read off the film's frame: the playhead at 1148 of 1920 pixels.
    expect(trackX(6.09)).toBeCloseTo(1148 * 0.75, 0);
  });
});

describe("recordingAt and filmAt", () => {
  it("should turn the film's time into the recording's and back", () => {
    expect(recordingAt(0)).toBe(FILM_STARTS_AT_S);
    expect(filmAt(recordingAt(4.2))).toBeCloseTo(4.2, 9);
  });
});

describe("heldTo", () => {
  it("should leave playback alone inside the range", () => {
    expect(heldTo(filmAt(RANGE.from + 1))).toBeNull();
  });

  it("should send playback to the range's start once it reaches the end", () => {
    expect(heldTo(filmAt(RANGE.to))).toBeCloseTo(filmAt(RANGE.from), 9);
  });

  it("should send playback to the range's start from before it", () => {
    expect(heldTo(0)).toBeCloseTo(filmAt(RANGE.from), 9);
  });

  it("should loop from just after the film's keyframe, which plays without a jump", () => {
    const to = heldTo(filmAt(RANGE.to)) ?? Number.NaN;
    expect(to).toBeGreaterThanOrEqual(LOOP_KEYFRAME_S);
    expect(to - LOOP_KEYFRAME_S).toBeLessThan(1 / 30);
    expect(heldTo(LOOP_KEYFRAME_S)).toBeNull();
  });

  it("should not jump again when a seek lands just before the start", () => {
    expect(heldTo(filmAt(RANGE.from) - 0.04)).toBeNull();
  });
});

describe("trackHeight", () => {
  it("should hold a screen and all the scrolling the film takes", () => {
    expect(trackHeight(LAYOUT)).toBe(800 + 400 + 4 * 640);
  });
});

describe("filmState", () => {
  it("should start at the window's place in the page, on the first step", () => {
    expect(filmState(0, LAYOUT)).toEqual({
      grown: 0,
      step: 0,
      immersed: false,
    });
  });

  it("should grow the window as soon as the page scrolls", () => {
    expect(filmState(200, LAYOUT).grown).toBeCloseTo(0.25, 9);
  });

  it("should fill the screen once pinned for the growing's length", () => {
    expect(filmState(800, LAYOUT).grown).toBe(1);
  });

  it("should move to the next step after each step's scrolling", () => {
    expect(filmState(800 + 639, LAYOUT).step).toBe(0);
    expect(filmState(800 + 640, LAYOUT).step).toBe(1);
    expect(filmState(800 + 3 * 640, LAYOUT).step).toBe(3);
  });

  it("should stay on the last step past the end", () => {
    expect(filmState(100_000, LAYOUT).step).toBe(3);
  });

  it("should leave the header while the window is below it", () => {
    expect(filmState(0, LAYOUT).immersed).toBe(false);
    expect(filmState(300, LAYOUT).immersed).toBe(false);
  });

  it("should take the header's place once the window reaches it", () => {
    // Pinned at 400, the window's top at the screen's own.
    expect(filmState(400, LAYOUT).immersed).toBe(true);
    expect(filmState(800 + 3 * 640, LAYOUT).immersed).toBe(true);
  });

  it("should give the header back once the window has scrolled away", () => {
    const letGo = 400 + 400 + 4 * 640;
    const height = LAYOUT.frame.height * frameTransform(1, LAYOUT).scale;
    expect(filmState(letGo + height - 1, LAYOUT).immersed).toBe(true);
    expect(filmState(letGo + height + 1, LAYOUT).immersed).toBe(false);
  });

  it("should count a film that starts at the top as grown", () => {
    const top = { ...LAYOUT, trackTop: 0, growPx: 0 };
    expect(filmState(0, top).grown).toBe(1);
  });
});

describe("smooth", () => {
  it("should keep the ends and the middle where they are", () => {
    expect(smooth(0)).toBe(0);
    expect(smooth(0.5)).toBe(0.5);
    expect(smooth(1)).toBe(1);
  });

  it("should hold outside the way between", () => {
    expect(smooth(-1)).toBe(0);
    expect(smooth(2)).toBe(1);
  });
});

describe("frameTransform", () => {
  it("should leave the window as it is before it grows", () => {
    expect(frameTransform(0, LAYOUT)).toEqual({ y: 0, scale: 1 });
  });

  it("should fill the screen's height when the screen is wider than the window", () => {
    const { scale, y } = frameTransform(1, LAYOUT);
    expect(LAYOUT.frame.height * scale).toBeCloseTo(800, 6);
    expect(y).toBeCloseTo(0, 6);
  });

  it("should fill the screen's width and centre it when the screen is taller", () => {
    const tall = { ...LAYOUT, viewport: { width: 1000, height: 900 } };
    const { scale, y } = frameTransform(1, tall);
    expect(LAYOUT.frame.width * scale).toBeCloseTo(1000, 6);
    expect(y).toBeCloseTo((900 - 820 * (1000 / 1312)) / 2, 6);
  });

  it("should leave a window it cannot measure alone", () => {
    const none = { ...LAYOUT, frame: { width: 0, height: 0 } };
    expect(frameTransform(1, none)).toEqual({ y: 0, scale: 1 });
  });
});

describe("onceStepAt", () => {
  it("should show each part for its time", () => {
    expect(onceStepAt(0, [100, 200])).toBe(0);
    expect(onceStepAt(100, [100, 200])).toBe(1);
  });

  it("should say it has played once every part is done, never going round", () => {
    expect(onceStepAt(300, [100, 200])).toBe(2);
    expect(onceStepAt(10_000, [100, 200])).toBe(2);
  });
});

describe("loaderFill", () => {
  it("should start grey", () => {
    expect(loaderFill(0, false)).toBe(0);
  });

  it("should keep moving while waiting without ever filling", () => {
    expect(loaderFill(1200, false)).toBeCloseTo(0.35, 9);
    expect(loaderFill(60_000, false)).toBeLessThan(0.7);
    expect(loaderFill(2400, false)).toBeGreaterThan(loaderFill(1200, false));
  });

  it("should fill once the page is ready", () => {
    expect(loaderFill(10, true)).toBe(1);
  });
});

describe("backdropAt", () => {
  it("should leave the page as it is before the window grows", () => {
    expect(backdropAt(0, LAYOUT)).toBe(0);
  });

  it("should be the app's frame once the window fills the screen", () => {
    expect(backdropAt(800, LAYOUT)).toBe(1);
    expect(backdropAt(800 + 3 * 640, LAYOUT)).toBe(1);
  });

  it("should darken while the window grows", () => {
    const half = backdropAt(400, LAYOUT);
    expect(half).toBeGreaterThan(0);
    expect(half).toBeLessThan(1);
  });

  it("should clear as the film scrolls away, and be gone after", () => {
    const letGo = 400 + 400 + 4 * 640;
    expect(backdropAt(letGo, LAYOUT)).toBe(1);
    expect(backdropAt(letGo + 240, LAYOUT)).toBeCloseTo(0.5, 9);
    expect(backdropAt(letGo + 480, LAYOUT)).toBe(0);
    expect(backdropAt(letGo + 5000, LAYOUT)).toBe(0);
  });
});
