import { describe, expect, it } from "vitest";
import {
  type HistoryWindow,
  keepFragment,
  keepingFragment,
} from "./kept-fragment";

/** The state Next's router writes with an address. */
const NEXTS = { __NA: true, __PRIVATE_NEXTJS_INTERNALS_TREE: {} };

describe("keepingFragment", () => {
  it("keeps the place gone to when Next writes back the address it started at", () => {
    expect(
      keepingFragment("http://app/?port=4780#/timeline", "/?port=4780", NEXTS),
    ).toBe("http://app/?port=4780#/timeline");
  });

  it("keeps the place gone to over the one Next started at", () => {
    expect(keepingFragment("http://app/#/agents", "/#/timeline", NEXTS)).toBe(
      "http://app/#/agents",
    );
  });

  it("keeps home when the address has no place in it", () => {
    expect(keepingFragment("http://app/", "/#/timeline", NEXTS)).toBe(
      "http://app/",
    );
  });

  it("leaves Next's write of another page alone", () => {
    expect(keepingFragment("http://app/#/agents", "/design/icons", NEXTS)).toBe(
      "/design/icons",
    );
  });

  it("leaves Next's write of other query parameters alone", () => {
    expect(keepingFragment("http://app/?port=4780#/agents", "/", NEXTS)).toBe(
      "/",
    );
  });

  it("leaves a write that is not Next's alone", () => {
    expect(keepingFragment("http://app/#/agents", "/", null)).toBe("/");
    expect(keepingFragment("http://app/#/agents", "/", { __NA: false })).toBe(
      "/",
    );
  });
});

describe("keepFragment", () => {
  /** A window whose history writes are recorded, and move its address. */
  function fakeWindow(href: string) {
    const writes: { data: unknown; url: string }[] = [];
    const win: HistoryWindow = {
      location: { href },
      history: {
        replaceState(data, _unused, url) {
          writes.push({ data, url: String(url) });
          win.location.href = new URL(String(url), win.location.href).href;
        },
      },
    };
    return { win, writes };
  }

  it("makes Next's writes keep the fragment, with the state it gave", () => {
    const { win, writes } = fakeWindow("http://app/#/timeline");
    keepFragment(win);

    win.history.replaceState(NEXTS, "", "/");

    expect(win.location.href).toBe("http://app/#/timeline");
    expect(writes).toEqual([{ data: NEXTS, url: "http://app/#/timeline" }]);
  });

  it("passes other writes through as they are", () => {
    const { win, writes } = fakeWindow("http://app/#/timeline");
    keepFragment(win);

    win.history.replaceState({ mine: true }, "", "/");

    expect(writes).toEqual([{ data: { mine: true }, url: "/" }]);
  });
});
