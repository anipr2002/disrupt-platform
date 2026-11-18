import { describe, expect, it } from "vitest";
import { momentKey, type PlotCursor, sceneMoment } from "./moment";

const cursor = (more: Partial<PlotCursor> = {}): PlotCursor => ({
  t0Ns: 100n,
  t1Ns: 200n,
  following: true,
  pointerNs: null,
  ...more,
});

describe("sceneMoment", () => {
  it("shows the moment under the pointer", () => {
    expect(sceneMoment(cursor({ pointerNs: 150n }), false)).toEqual({
      tNs: 150n,
      live: false,
    });
  });

  it("follows the machine live while the plots do", () => {
    expect(sceneMoment(cursor(), false)).toEqual({ tNs: 200n, live: true });
  });

  it("shows the right-hand edge while the plots are paused", () => {
    expect(sceneMoment(cursor({ following: false }), false)).toEqual({
      tNs: 200n,
      live: false,
    });
  });

  it("is never live for a recording played back", () => {
    expect(sceneMoment(cursor(), true)).toEqual({ tNs: 200n, live: false });
  });

  it("follows live before the plots have shown anything", () => {
    expect(sceneMoment(null, false)).toEqual({ tNs: null, live: true });
  });
});

describe("momentKey", () => {
  it("differs between moments", () => {
    expect(momentKey({ tNs: 1n, live: false })).not.toBe(
      momentKey({ tNs: 2n, live: false }),
    );
  });
});
