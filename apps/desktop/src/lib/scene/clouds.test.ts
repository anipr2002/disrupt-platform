import { describe, expect, it } from "vitest";
import {
  ASK_EVERY_MS,
  CloudAsking,
  cloudBudget,
  cloudLine,
  colourByHeight,
  linearColours,
  MOST_POINTS,
} from "./clouds";

describe("cloudBudget", () => {
  it("gives one camera a point for every 2 × 2 pixels of the view", () => {
    expect(cloudBudget(800 * 600, 1)).toBe(120_000);
  });

  it("shares the pixels between the cameras shown", () => {
    expect(cloudBudget(800 * 600, 3)).toBe(40_000);
  });

  it("never asks for more than the engine sends any view", () => {
    expect(cloudBudget(8000 * 6000, 1)).toBe(MOST_POINTS);
  });

  it("asks for at least one point from a view not laid out yet", () => {
    expect(cloudBudget(0, 1)).toBe(1);
  });
});

describe("colourByHeight", () => {
  /** A placement that lifts every point by 1,000 mm and keeps metres as millimetres. */
  const lifted = [1000, 0, 0, 0, 0, 1000, 0, 0, 0, 0, 1000, 0, 0, 0, 1000, 1];
  const low: [number, number, number] = [200, 220, 240];
  const high: [number, number, number] = [0, 20, 40];

  it("colours the lowest point low and the highest high, by height in the world", () => {
    const positions = new Float32Array([0, 0, 0.5, 0, 0, 0.1, 0, 0, 0.3]);
    const into = new Uint8Array(9);

    colourByHeight(positions, 3, lifted, into, low, high);

    expect([...into]).toEqual([0, 20, 40, 200, 220, 240, 100, 120, 140]);
  });

  it("measures height after the placement, not in the camera's own frame", () => {
    // Turned so the camera's y points up in the world.
    const turned = [1000, 0, 0, 0, 0, 0, 1000, 0, 0, -1000, 0, 0, 0, 0, 0, 1];
    const positions = new Float32Array([0, 1, 0, 0, 0, 5]);
    const into = new Uint8Array(6);

    colourByHeight(positions, 2, turned, into, low, high);

    expect([...into]).toEqual([0, 20, 40, 200, 220, 240]);
  });

  it("colours a flat cloud all high", () => {
    const positions = new Float32Array([0, 0, 1, 5, 5, 1]);
    const into = new Uint8Array(6);

    colourByHeight(positions, 2, lifted, into, low, high);

    expect([...into]).toEqual([0, 20, 40, 0, 20, 40]);
  });
});

describe("cloudLine", () => {
  const offset = -new Date().getTimezoneOffset() * 60e9;
  const at = (ms: number) => BigInt(ms) * 1_000_000n - BigInt(offset);

  it("says how many points are shown of how many the cloud had", () => {
    const line = cloudLine(
      { count: 43_396, of: 921_600, tNs: at(0) },
      { tNs: null, live: true },
    );

    expect([line.shown, line.of]).toEqual(["43,396", "921,600"]);
  });

  it("says only how many points there are when none was left out", () => {
    const line = cloudLine(
      { count: 43_396, of: 43_396, tNs: at(0) },
      { tNs: null, live: true },
    );

    expect([line.shown, line.of]).toEqual(["43,396", null]);
  });

  it("says when the cloud was taken, to the millisecond, on this computer's clock", () => {
    const line = cloudLine(
      { count: 1, of: 1, tNs: at(((10 * 60 + 42) * 60 + 13) * 1000 + 512) },
      { tNs: null, live: true },
    );

    expect(line.time).toBe("10:42:13.512");
  });

  it("says how long before the moment shown a cloud was taken, when it might be mistaken for it", () => {
    const line = cloudLine(
      { count: 1, of: 1, tNs: at(1_000) },
      { tNs: at(2_600), live: false },
    );

    expect(line.lag).toBe("1.6 s before");
  });

  it("says nothing of a cloud taken just before the moment shown", () => {
    const line = cloudLine(
      { count: 1, of: 1, tNs: at(1_000) },
      { tNs: at(1_200), live: false },
    );

    expect(line.lag).toBeNull();
  });
});

describe("CloudAsking", () => {
  const live = { tNs: 5n, live: true };

  it("asks for a new cloud while the scene is live", () => {
    const asking = new CloudAsking();

    expect(asking.next(live)).toEqual({ atNs: null });
  });

  it("keeps one request in flight at a time", () => {
    const asking = new CloudAsking();
    asking.next(live);

    expect(asking.next(live)).toBeNull();
  });

  it("asks again once a live cloud arrives and a tenth of a second has passed", () => {
    const asking = new CloudAsking();
    asking.next(live, 1000);

    asking.arrived();

    expect(asking.next(live, 1000 + ASK_EVERY_MS)).toEqual({ atNs: null });
  });

  it("asks for a live cloud no more than ten times a second", () => {
    const asking = new CloudAsking();
    asking.next(live, 1000);
    asking.arrived();

    expect(asking.next(live, 1040)).toBeNull();
    expect(asking.waitMs(live, 1040)).toBe(ASK_EVERY_MS - 40);
    expect(asking.next(live, 1100)).toEqual({ atNs: null });
  });

  it("asks for a moment past at once, however soon after a live cloud", () => {
    const asking = new CloudAsking();
    asking.next(live, 1000);
    asking.arrived();

    expect(asking.next({ tNs: 70n, live: false }, 1001)).toEqual({ atNs: 70n });
  });

  it("asks for the cloud at the moment shown while it is not live", () => {
    const asking = new CloudAsking();

    expect(asking.next({ tNs: 70n, live: false })).toEqual({ atNs: 70n });
  });

  it("does not ask twice for the same moment", () => {
    const asking = new CloudAsking();
    asking.next({ tNs: 70n, live: false });
    asking.arrived();

    expect(asking.next({ tNs: 70n, live: false })).toBeNull();
  });

  it("asks for the moment that came while it waited, once the cloud before arrives", () => {
    const asking = new CloudAsking();
    asking.next({ tNs: 70n, live: false }, 1000);
    asking.next({ tNs: 80n, live: false }, 1050);
    asking.next({ tNs: 90n, live: false }, 1090);

    asking.arrived();

    expect(asking.next(asking.wanted ?? live, 1100)).toEqual({ atNs: 90n });
  });

  it("asks for a moment past no more than ten times a second while it plays on", () => {
    const asking = new CloudAsking();
    asking.next({ tNs: 70n, live: false }, 1000);
    asking.arrived();

    expect(asking.next({ tNs: 80n, live: false }, 1016)).toBeNull();
    expect(asking.waitMs({ tNs: 80n, live: false }, 1016)).toBe(
      ASK_EVERY_MS - 16,
    );
    expect(asking.next({ tNs: 90n, live: false }, 1100)).toEqual({
      atNs: 90n,
    });
  });

  it("asks for a moment past held back by the pace once it is time, not before", () => {
    const asking = new CloudAsking();
    asking.next({ tNs: 70n, live: false }, 1000);
    asking.arrived();
    asking.next({ tNs: 80n, live: false }, 1050);

    expect(asking.next({ tNs: 80n, live: false }, 1099)).toBeNull();
    expect(asking.next({ tNs: 80n, live: false }, 1100)).toEqual({
      atNs: 80n,
    });
  });

  it("waits for nothing when the moment past shown was asked for already", () => {
    const asking = new CloudAsking();
    asking.next({ tNs: 70n, live: false }, 1000);
    asking.arrived();

    expect(asking.waitMs({ tNs: 70n, live: false }, 1010)).toBe(0);
  });

  it("asks for nothing before the plots have shown a moment", () => {
    const asking = new CloudAsking();

    expect(asking.next({ tNs: null, live: false })).toBeNull();
  });

  it("asks again for a moment whose cloud failed, when it is shown again", () => {
    const asking = new CloudAsking();
    asking.next({ tNs: 70n, live: false }, 1000);

    asking.failed();

    expect(asking.next({ tNs: 70n, live: false }, 1100)).toEqual({
      atNs: 70n,
    });
  });
});

describe("linearColours", () => {
  it("turns a camera's sRGB bytes into linear light, as three.js expects of vertex colours", () => {
    const into = new Uint16Array(3);

    linearColours(new Uint8Array([0, 128, 255]), 1, into);

    // sRGB 128 is about 21.6 % of full light.
    expect([into[0], Math.round((into[1] / 65535) * 1000), into[2]]).toEqual([
      0, 216, 65535,
    ]);
  });
});
