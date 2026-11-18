import { describe, expect, it } from "vitest";
import type { MachineHealth, PartHealth } from "@/lib/datalink/client";
import {
  addRemotePart,
  hiddenComponents,
  partOf,
  remotePartsOf,
  remoteStates,
  removeRemotePart,
} from "./machine-parts";

const config = (value: unknown) => `${JSON.stringify(value, null, 2)}\n`;

const health = (parts: Partial<PartHealth>[]): MachineHealth => ({
  starting: false,
  parts: parts.map((p) => ({
    api: "rdk:component:sensor",
    name: "sensor1",
    state: "ready",
    error: null,
    sinceMs: null,
    ...p,
  })),
  modules: [],
});

describe("remotePartsOf", () => {
  it("should list the remotes in the order written, with an empty prefix when none is set", () => {
    const text = config({
      remotes: [
        { name: "arm-pi", address: "10.0.0.5:8080", prefix: "arm-" },
        { name: "cam-pi", address: "cam-pi.local:8080" },
      ],
    });

    expect(remotePartsOf(text)).toEqual([
      { name: "arm-pi", address: "10.0.0.5:8080", prefix: "arm-" },
      { name: "cam-pi", address: "cam-pi.local:8080", prefix: "" },
    ]);
  });

  it("should give none for a configuration without remotes", () => {
    expect(remotePartsOf(config({ components: [] }))).toEqual([]);
  });

  it("should give null for text that is not a configuration", () => {
    expect(remotePartsOf("{ not json")).toBeNull();
  });

  it("should skip an entry with no name or no address", () => {
    const text = config({ remotes: [{ name: "x" }, { address: "a:1" }] });

    expect(remotePartsOf(text)).toEqual([]);
  });
});

describe("addRemotePart", () => {
  it("should add the remote after the others, keeping the file's indentation", () => {
    const text = config({ components: [] });

    const changed = addRemotePart(text, {
      name: "arm-pi",
      address: " 10.0.0.5:8080 ",
      prefix: "arm-",
    });

    expect(changed).toEqual({
      text: config({
        components: [],
        remotes: [{ name: "arm-pi", address: "10.0.0.5:8080", prefix: "arm-" }],
      }),
    });
  });

  it("should leave the prefix out when none is given", () => {
    const changed = addRemotePart(config({}), {
      name: "arm-pi",
      address: "arm-pi.local:8080",
      prefix: "",
    });

    expect(changed).toEqual({
      text: config({
        remotes: [{ name: "arm-pi", address: "arm-pi.local:8080" }],
      }),
    });
  });

  it("should refuse a name another remote has", () => {
    const text = config({ remotes: [{ name: "arm-pi", address: "a:1" }] });

    expect(
      addRemotePart(text, { name: "arm-pi", address: "b:2", prefix: "" }),
    ).toEqual({ problem: "Another part is called arm-pi already" });
  });

  it("should refuse an address with no port", () => {
    expect(
      addRemotePart(config({}), {
        name: "arm-pi",
        address: "10.0.0.5",
        prefix: "",
      }),
    ).toEqual({
      problem: "An address is a host and a port, such as 10.0.0.5:8080",
    });
  });

  it("should refuse a port out of range", () => {
    expect(
      addRemotePart(config({}), {
        name: "arm-pi",
        address: "10.0.0.5:70000",
        prefix: "",
      }),
    ).toEqual({
      problem: "An address is a host and a port, such as 10.0.0.5:8080",
    });
  });

  it("should refuse a name with a space", () => {
    expect(
      addRemotePart(config({}), {
        name: "arm pi",
        address: "a:1",
        prefix: "",
      }),
    ).toEqual({
      problem:
        "A name holds only letters, digits, - and _, and starts with a letter or a digit",
    });
  });

  it("should refuse a prefix with a character a name cannot hold", () => {
    expect(
      addRemotePart(config({}), {
        name: "arm-pi",
        address: "a:1",
        prefix: "arm:",
      }),
    ).toEqual({ problem: "A prefix holds only letters, digits, - and _" });
  });

  it("should say to fix the file when it is not JSON", () => {
    expect(
      addRemotePart("{", { name: "arm-pi", address: "a:1", prefix: "" }),
    ).toEqual({ problem: expect.stringMatching(/^Fix the file first/) });
  });
});

describe("removeRemotePart", () => {
  it("should take out only the remote named", () => {
    const text = config({
      remotes: [
        { name: "arm-pi", address: "a:1" },
        { name: "cam-pi", address: "b:2" },
      ],
    });

    expect(removeRemotePart(text, "arm-pi")).toEqual({
      text: config({ remotes: [{ name: "cam-pi", address: "b:2" }] }),
    });
  });

  it("should say so when no remote has that name", () => {
    expect(removeRemotePart(config({ remotes: [] }), "arm-pi")).toEqual({
      problem: "No part is called arm-pi",
    });
  });
});

describe("partOf", () => {
  const remotes = [
    { name: "arm-pi", address: "a:1", prefix: "arm-" },
    { name: "cam-pi", address: "b:2", prefix: "" },
  ];

  it("should place a component the configuration holds on this part", () => {
    expect(partOf("sensor1", ["sensor1"], remotes)).toEqual({ on: "here" });
  });

  it("should place a component on the remote whose prefix starts its name", () => {
    expect(partOf("arm-motor1", ["sensor1"], remotes)).toEqual({
      on: "remote",
      remote: "arm-pi",
    });
  });

  it("should place a component on the one remote without a prefix when no prefix fits", () => {
    expect(partOf("camera1", ["sensor1"], remotes)).toEqual({
      on: "remote",
      remote: "cam-pi",
    });
  });

  it("should not guess between several remotes without a prefix", () => {
    const two = [
      { name: "a", address: "a:1", prefix: "" },
      { name: "b", address: "b:2", prefix: "" },
    ];

    expect(partOf("camera1", [], two)).toEqual({ on: "unknown" });
  });

  it("should not guess when the configuration is not known", () => {
    expect(partOf("camera1", null, null)).toEqual({ on: "unknown" });
  });

  it("should place everything on this part when it has no remotes", () => {
    expect(partOf("builtin", ["sensor1"], [])).toEqual({ on: "here" });
  });
});

describe("hiddenComponents", () => {
  it("should name a component two parts both have, once", () => {
    const both = health([
      { name: "sensor1" },
      { name: "sensor1" },
      { name: "motor1" },
    ]);

    expect(hiddenComponents(both)).toEqual([
      { api: "rdk:component:sensor", name: "sensor1" },
    ]);
  });

  it("should not count the same name on two kinds", () => {
    const two = health([
      { name: "thing", api: "rdk:component:sensor" },
      { name: "thing", api: "rdk:component:motor" },
    ]);

    expect(hiddenComponents(two)).toEqual([]);
  });

  it("should give none before viam-server has said anything", () => {
    expect(hiddenComponents(null)).toEqual([]);
  });
});

describe("remoteStates", () => {
  it("should give each remote viam-server reports, with why it failed", () => {
    const states = remoteStates(
      health([
        { api: "rdk:remote:", name: "arm-pi", state: "ready" },
        {
          api: "rdk:remote:",
          name: "cam-pi",
          state: "unhealthy",
          error: "cannot reach it",
        },
        { name: "sensor1" },
      ]),
    );

    expect(states).toEqual(
      new Map([
        ["arm-pi", { state: "ready", error: null }],
        ["cam-pi", { state: "unhealthy", error: "cannot reach it" }],
      ]),
    );
  });
});
