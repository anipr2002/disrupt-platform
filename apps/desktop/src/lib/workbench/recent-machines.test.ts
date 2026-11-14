import { describe, expect, it } from "vitest";
import {
  forget,
  knownKeyId,
  MOST_RECENT,
  matchRecent,
  parseRecent,
  remember,
  seenWhen,
  serializeRecent,
} from "./recent-machines";

const machine = (address: string, keyId: string | null = null) => ({
  address,
  keyId,
  components: [] as string[],
  seenAt: 0,
  config: null as string | null,
});

const ran = (config: string, address = "localhost:8080") => ({
  ...machine(address),
  config,
});

describe("remember", () => {
  it("puts the newest machine first", () => {
    expect(remember([machine("a:1")], machine("b:1"))).toEqual([
      machine("b:1"),
      machine("a:1"),
    ]);
  });

  it("keeps one entry per address, with the newest key id", () => {
    expect(
      remember([machine("a:1"), machine("b:1", "old")], machine("b:1", "new")),
    ).toEqual([machine("b:1", "new"), machine("a:1")]);
  });

  it("forgets the oldest beyond the limit", () => {
    let list = [machine("first:1")];
    for (let n = 0; n < MOST_RECENT; n++) {
      list = remember(list, machine(`m${n}:1`));
    }

    expect(list.length).toBe(MOST_RECENT);
    expect(list.some((m) => m.address === "first:1")).toBe(false);
  });
});

describe("remember, for machines this app ran", () => {
  it("keeps two files that serve on the same address apart", () => {
    expect(
      remember([ran("/robots/a.json")], ran("/robots/b.json")).map(
        (m) => m.config,
      ),
    ).toEqual(["/robots/b.json", "/robots/a.json"]);
  });

  it("keeps one entry per file", () => {
    expect(
      remember(
        [ran("/robots/a.json", "localhost:8080")],
        ran("/robots/a.json", "localhost:9090"),
      ),
    ).toEqual([ran("/robots/a.json", "localhost:9090")]);
  });

  it("forgets a file it ran by its path", () => {
    expect(
      forget(
        [ran("/robots/a.json"), machine("localhost:8080")],
        "/robots/a.json",
      ),
    ).toEqual([machine("localhost:8080")]);
  });

  it("matches part of the file's path", () => {
    expect(
      matchRecent([ran("/robots/arm-bench.json"), machine("b:1")], "bench"),
    ).toEqual([ran("/robots/arm-bench.json")]);
  });
});

describe("forget", () => {
  it("takes one machine off the list", () => {
    expect(forget([machine("a:1"), machine("b:1")], "a:1")).toEqual([
      machine("b:1"),
    ]);
  });
});

describe("parseRecent", () => {
  it("reads back what was saved", () => {
    const list = [machine("a:1", "key-1"), machine("b:1")];

    expect(parseRecent(serializeRecent(list))).toEqual(list);
  });

  it("is empty when nothing was saved", () => {
    expect(parseRecent(null)).toEqual([]);
  });

  it("is empty when what was saved is not JSON", () => {
    expect(parseRecent("{nope")).toEqual([]);
  });

  it("is empty when what was saved is not a list", () => {
    expect(parseRecent('{"address":"a:1"}')).toEqual([]);
  });

  it("drops entries that are not machines", () => {
    expect(
      parseRecent(
        JSON.stringify([
          machine("a:1"),
          { address: 4 },
          { address: "" },
          { address: "b:1", keyId: 7 },
          null,
        ]),
      ),
    ).toEqual([machine("a:1")]);
  });

  it("reads back the components and when it was seen", () => {
    const list = [
      { ...machine("a:1"), components: ["motor1", "imu1"], seenAt: 1_700 },
    ];

    expect(parseRecent(serializeRecent(list))).toEqual(list);
  });

  it("reads an entry saved before components and times were kept", () => {
    expect(parseRecent('[{"address":"a:1","keyId":null}]')).toEqual([
      machine("a:1"),
    ]);
  });

  it("ignores components and times that are not well formed", () => {
    expect(
      parseRecent(
        '[{"address":"a:1","keyId":null,"components":[1],"seenAt":"today"}]',
      ),
    ).toEqual([machine("a:1")]);
  });

  it("reads back the file a machine was run from", () => {
    const list = [ran("/robots/a.json")];

    expect(parseRecent(serializeRecent(list))).toEqual(list);
  });

  it("never keeps a key that was somehow saved", () => {
    const saved = JSON.stringify([
      { address: "a:1", keyId: "k", key: "s3cret" },
    ]);

    expect(JSON.stringify(parseRecent(saved))).not.toContain("s3cret");
  });
});

describe("seenWhen", () => {
  const now = new Date(2026, 10, 13, 15, 0).getTime();
  const at = (...parts: [number, number, number, number, number]) =>
    new Date(...parts).getTime();

  it("says nothing when the time is not known", () => {
    expect(seenWhen(0, now)).toBeNull();
  });

  it("says just now within the minute", () => {
    expect(seenWhen(now - 30_000, now)).toBe("just now");
  });

  it("counts minutes within the hour", () => {
    expect(seenWhen(now - 12 * 60_000, now)).toBe("12 min ago");
  });

  it("counts hours earlier the same day", () => {
    expect(seenWhen(at(2026, 10, 13, 11, 30), now)).toBe("3 h ago");
  });

  it("says yesterday for the day before, however few hours ago", () => {
    expect(seenWhen(at(2026, 10, 12, 23, 0), now)).toBe("yesterday");
  });

  it("counts days within the week", () => {
    expect(seenWhen(at(2026, 10, 9, 9, 0), now)).toBe("4 days ago");
  });

  it("gives the date after a week", () => {
    expect(seenWhen(at(2026, 9, 2, 9, 0), now)).toBe("2 Oct");
  });

  it("gives the year when it was another year", () => {
    expect(seenWhen(at(2025, 11, 30, 9, 0), now)).toBe("30 Dec 2025");
  });

  it("says just now for a time a little ahead of this clock", () => {
    expect(seenWhen(now + 5_000, now)).toBe("just now");
  });
});

describe("matchRecent", () => {
  const list = [
    { ...machine("rover.local:8080"), components: ["left-wheel", "imu"] },
    { ...machine("192.168.1.42:8080"), components: ["arm"] },
  ];

  it("keeps every machine when nothing is typed", () => {
    expect(matchRecent(list, "  ")).toEqual(list);
  });

  it("matches part of an address", () => {
    expect(matchRecent(list, "1.42")).toEqual([list[1]]);
  });

  it("matches a component's name, ignoring case", () => {
    expect(matchRecent(list, "WHEEL")).toEqual([list[0]]);
  });

  it("matches nothing for a new address", () => {
    expect(matchRecent(list, "10.0.0.9")).toEqual([]);
  });
});

describe("knownKeyId", () => {
  const list = [machine("a:1", "remembered")];

  it("offers the key id the engine is presenting", () => {
    expect(knownKeyId(list, "a:1", "presented")).toBe("presented");
  });

  it("offers the key id used last time when the engine has none", () => {
    expect(knownKeyId(list, "a:1", null)).toBe("remembered");
  });

  it("offers nothing for a machine never given a key", () => {
    expect(knownKeyId(list, "b:1", null)).toBe("");
  });
});
