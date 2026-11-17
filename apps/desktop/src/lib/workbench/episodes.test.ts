import { describe, expect, it } from "vitest";
import type { Episode, OpenEpisode } from "@/lib/datalink/client";
import {
  episodeBars,
  episodeCountWords,
  episodeDetail,
  episodesKey,
  episodeTitle,
  lengthText,
  markedByWords,
} from "./episodes";

const S = 1_000_000_000n;
/** 17 Nov 2026, 14:05:09 UTC. */
const AT = 1_794_924_309n * S;

const episode = (overrides: Partial<Episode> = {}): Episode => ({
  episode: 1,
  name: "Episode 1",
  t0Ns: AT + 2n * S,
  t1Ns: AT + 4n * S,
  note: "",
  by: "operator",
  ...overrides,
});

const open = (startedNs: bigint): OpenEpisode => ({
  episode: 9,
  name: "Episode 9",
  machine: "bench:8080",
  startedNs,
});

describe("episodeBars", () => {
  it("places an episode across the window by where it began and ended", () => {
    const [bar] = episodeBars([episode()], null, AT, AT + 10n * S);

    expect([bar.left, bar.width, bar.open]).toEqual([0.2, 0.2, false]);
  });

  it("cuts an episode off at the window's edges", () => {
    const [bar] = episodeBars(
      [episode({ t0Ns: AT - 5n * S, t1Ns: AT + 5n * S })],
      null,
      AT,
      AT + 10n * S,
    );

    expect([bar.left, bar.width]).toEqual([0, 0.5]);
  });

  it("leaves out an episode wholly outside the window", () => {
    const bars = episodeBars(
      [episode({ t0Ns: AT + 20n * S, t1Ns: AT + 30n * S })],
      null,
      AT,
      AT + 10n * S,
    );

    expect(bars).toEqual([]);
  });

  it("runs the open episode from where it began to the window's end", () => {
    const [bar] = episodeBars([], open(AT + 6n * S), AT, AT + 10n * S);

    expect([bar.left, bar.width, bar.open, bar.name]).toEqual([
      0.6,
      0.4,
      true,
      "Episode 9",
    ]);
  });

  it("leaves out an open episode that began after the window", () => {
    expect(episodeBars([], open(AT + 11n * S), AT, AT + 10n * S)).toEqual([]);
  });

  it("gives nothing for a window with no length", () => {
    expect(episodeBars([episode()], null, AT, AT)).toEqual([]);
  });

  it("keeps each bar's own times, for going to it", () => {
    const [bar] = episodeBars(
      [episode({ t0Ns: AT - 5n * S, t1Ns: AT + 5n * S })],
      null,
      AT,
      AT + 10n * S,
    );

    expect([bar.t0Ns, bar.t1Ns]).toEqual([AT - 5n * S, AT + 5n * S]);
  });
});

describe("episodesKey", () => {
  it("is the same for two answers that show the same", () => {
    expect(episodesKey({ episodes: [episode()], open: open(AT) })).toBe(
      episodesKey({ episodes: [episode()], open: open(AT) }),
    );
  });

  it("changes when an episode is renamed, noted, added, or ended", () => {
    const before = episodesKey({ episodes: [episode()], open: open(AT) });

    expect(
      [
        { episodes: [episode({ name: "stall" })], open: open(AT) },
        { episodes: [episode({ note: "kd 0.05" })], open: open(AT) },
        { episodes: [episode(), episode({ episode: 2 })], open: open(AT) },
        { episodes: [episode()], open: null },
      ].map((page) => episodesKey(page) === before),
    ).toEqual([false, false, false, false]);
  });
});

describe("lengthText", () => {
  it("gives whole milliseconds under a second", () => {
    expect(lengthText(350_400_000n)).toBe("350 ms");
  });

  it("gives seconds to a tenth under a minute", () => {
    expect(lengthText(4_250_000_000n)).toBe("4.3 s");
  });

  it("gives minutes and seconds from a minute on", () => {
    expect(lengthText(245n * S)).toBe("4 min 05 s");
  });
});

describe("episodeDetail", () => {
  it("says when it began, to the second, and how long it ran", () => {
    expect(episodeDetail(episode(), "UTC")).toBe("14:05:11 · 2.0 s");
  });
});

describe("markedByWords", () => {
  it("says nothing of the operator's own", () => {
    expect(markedByWords(episode())).toBeNull();
  });

  it("names the agent that marked one", () => {
    expect(markedByWords(episode({ by: "Claude Code" }))).toBe(
      "Marked by Claude Code",
    );
  });
});

describe("episodeTitle", () => {
  it("gives the name, when and how long, for the operator's own", () => {
    expect(episodeTitle(episode({ name: "grasp" }), "UTC")).toBe(
      "grasp · 14:05:11 · 2.0 s",
    );
  });

  it("adds who marked it and the note below", () => {
    expect(
      episodeTitle(
        episode({
          name: "attempt 3",
          by: "Claude Code",
          note: "overshot\nby 4%",
        }),
        "UTC",
      ),
    ).toBe(
      "attempt 3 · 14:05:11 · 2.0 s · Marked by Claude Code\novershot\nby 4%",
    );
  });
});

describe("episodeCountWords", () => {
  it("counts one without a plural", () => {
    expect(episodeCountWords(1)).toBe("1 episode");
  });

  it("counts several", () => {
    expect(episodeCountWords(12)).toBe("12 episodes");
  });
});
