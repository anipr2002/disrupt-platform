import { describe, expect, it } from "vitest";
import {
  addPart,
  addShellService,
  COMPONENT_KINDS,
  isDebug,
  modelFor,
  nextPartName,
  partNameProblem,
  partsOf,
  removePart,
  setDebug,
} from "./config-parts";

const config = (components: unknown[], more: object = {}) =>
  `${JSON.stringify(
    { network: { bind_address: "localhost:8080" }, components, ...more },
    null,
    2,
  )}\n`;

const MOTOR = {
  name: "motor-1",
  api: "rdk:component:motor",
  model: "rdk:builtin:fake",
};

describe("partsOf", () => {
  it("lists the components in the order written", () => {
    expect(
      partsOf(
        config([
          MOTOR,
          { name: "cam", api: "rdk:component:camera", model: "webcam" },
        ]),
      ),
    ).toEqual([
      {
        name: "motor-1",
        api: "rdk:component:motor",
        model: "rdk:builtin:fake",
      },
      { name: "cam", api: "rdk:component:camera", model: "webcam" },
    ]);
  });

  it("lists none for a configuration with no components", () => {
    expect(partsOf("{}")).toEqual([]);
  });

  it("is null for text that is not a configuration", () => {
    expect(partsOf("{ not json")).toBeNull();
    expect(partsOf("[]")).toBeNull();
  });

  it("passes over an entry that is not a component", () => {
    expect(partsOf(config([MOTOR, "stray", { name: 3 }]))).toEqual([MOTOR]);
  });
});

describe("addPart", () => {
  it("adds the component with no attributes, after the others", () => {
    const added = addPart(config([MOTOR]), {
      kind: "servo",
      model: "fake",
      name: "servo-1",
    });

    expect("text" in added && JSON.parse(added.text).components).toEqual([
      MOTOR,
      {
        name: "servo-1",
        api: "rdk:component:servo",
        model: "rdk:builtin:fake",
        attributes: {},
      },
    ]);
  });

  it("starts the list of components when there is none", () => {
    const added = addPart("{}", {
      kind: "motor",
      model: "fake",
      name: "m",
    });

    expect("text" in added && partsOf(added.text)).toEqual([
      { name: "m", api: "rdk:component:motor", model: "rdk:builtin:fake" },
    ]);
  });

  it("keeps the rest of the file as it was", () => {
    const text = config([], { modules: [{ name: "x" }] });

    const added = addPart(text, { kind: "motor", model: "fake", name: "m" });

    const after = "text" in added ? JSON.parse(added.text) : null;
    expect(after.network).toEqual({ bind_address: "localhost:8080" });
    expect(after.modules).toEqual([{ name: "x" }]);
  });

  it("keeps the file's indentation and its last line break", () => {
    const text = `${JSON.stringify({ components: [] }, null, 4)}\n`;

    const added = addPart(text, { kind: "motor", model: "fake", name: "m" });

    expect("text" in added && added.text).toMatch(/^\{\n {4}"components"/);
    expect("text" in added && added.text.endsWith("}\n")).toBe(true);
  });

  it("says why it cannot add to text that is not a configuration", () => {
    expect(
      addPart("{ oops", { kind: "motor", model: "fake", name: "m" }),
    ).toEqual({
      problem: expect.stringMatching(/^Fix the file first: Not JSON/),
    });
  });

  it("refuses a name something has already, a service's included", () => {
    const text = config([MOTOR], {
      services: [{ name: "planner", api: "rdk:service:motion" }],
    });

    expect(
      addPart(text, { kind: "motor", model: "fake", name: "motor-1" }),
    ).toEqual({ problem: "Something is called motor-1 already" });
    expect(
      addPart(text, { kind: "motor", model: "fake", name: "planner" }),
    ).toEqual({ problem: "Something is called planner already" });
  });

  it("refuses a component with no model", () => {
    expect(
      addPart("{}", { kind: "pose_tracker", model: " ", name: "pt" }),
    ).toEqual({ problem: "A component needs a model" });
  });
});

describe("removePart", () => {
  it("takes the component out and leaves the others", () => {
    const servo = {
      name: "servo-1",
      api: "rdk:component:servo",
      model: "rdk:builtin:fake",
    };

    const removed = removePart(config([MOTOR, servo]), "motor-1");

    expect("text" in removed && partsOf(removed.text)).toEqual([servo]);
  });

  it("says why it cannot change text that is not a configuration", () => {
    expect(removePart("nope", "motor-1")).toEqual({
      problem: expect.stringMatching(/^Fix the file first/),
    });
  });
});

describe("modelFor", () => {
  it("reads a bare word as one of viam-server's own models", () => {
    expect(modelFor("fake")).toBe("rdk:builtin:fake");
    expect(modelFor(" webcam ")).toBe("rdk:builtin:webcam");
  });

  it("keeps a module's model as it is written", () => {
    expect(modelFor("viam:raspberry-pi:rpi")).toBe("viam:raspberry-pi:rpi");
  });
});

describe("nextPartName", () => {
  it("names a component for its kind, counting from 1", () => {
    expect(nextPartName("motor", [])).toBe("motor-1");
    expect(nextPartName("movement_sensor", [])).toBe("movement-sensor-1");
  });

  it("takes the first number nothing has", () => {
    expect(nextPartName("motor", ["motor-1", "motor-3"])).toBe("motor-2");
  });
});

describe("partNameProblem", () => {
  it("accepts letters, digits, - and _", () => {
    expect(partNameProblem("left_wheel-2", [])).toBeNull();
  });

  it("refuses an empty name", () => {
    expect(partNameProblem("", [])).toBe("A component needs a name");
  });

  it("refuses a name that starts with a sign or holds a space", () => {
    for (const name of ["-arm", "left wheel", "arm/1"]) {
      expect(partNameProblem(name, [])).toMatch(/^A name holds only/);
    }
  });
});

describe("COMPONENT_KINDS", () => {
  it("offers each kind once", () => {
    const kinds = COMPONENT_KINDS.map((k) => k.kind);

    expect(new Set(kinds).size).toBe(kinds.length);
  });

  it("starts every kind with a model viam-server has, but the pose tracker", () => {
    for (const { kind, model } of COMPONENT_KINDS) {
      if (kind === "pose_tracker") expect(model).toBe("");
      else expect(model).not.toBe("");
    }
  });
});

describe("debug logging", () => {
  const OURS = [
    { pattern: "*", level: "debug" },
    { pattern: "rdk.networking.grpc_requests", level: "info" },
  ];

  it("is off unless the file turns it on", () => {
    expect(isDebug(config([]))).toBe(false);
    expect(isDebug("{ not json")).toBe(false);
  });

  it("is on when viam-server's own setting says so", () => {
    expect(isDebug(config([], { debug: true }))).toBe(true);
  });

  it("is turned on with every logger at debug but that of every call answered", () => {
    const on = setDebug(config([MOTOR]), true);

    const after = "text" in on ? JSON.parse(on.text) : null;
    expect(after.log).toEqual(OURS);
    expect(after.components).toEqual([MOTOR]);
    expect(after).not.toHaveProperty("debug");
    expect("text" in on && isDebug(on.text)).toBe(true);
  });

  it("leaves other log patterns as they were, on and off", () => {
    const mine = { pattern: "rdk.resource_manager.*", level: "debug" };
    const on = setDebug(config([], { log: [mine] }), true);
    const off = "text" in on ? setDebug(on.text, false) : on;

    expect("text" in on && JSON.parse(on.text).log).toEqual([mine, ...OURS]);
    expect("text" in off && JSON.parse(off.text).log).toEqual([mine]);
  });

  it("is turned off by taking out the patterns and viam-server's own setting", () => {
    const on = setDebug(config([], { debug: true }), true);
    const off = "text" in on ? setDebug(on.text, false) : on;

    const after = "text" in off ? JSON.parse(off.text) : null;
    expect(after).not.toHaveProperty("debug");
    expect(after).not.toHaveProperty("log");
    expect("text" in off && isDebug(off.text)).toBe(false);
  });

  it("says why it cannot change text that is not a configuration", () => {
    expect(setDebug("nope", true)).toEqual({
      problem: expect.stringMatching(/^Fix the file first/),
    });
  });
});

describe("addShellService", () => {
  const services = (text: string) =>
    (JSON.parse(text) as { services: unknown[] }).services;

  it("adds viam-server's own shell after the other services", () => {
    const motion = { name: "planner", api: "rdk:service:motion", model: "x" };
    const changed = addShellService(config([], { services: [motion] }));

    expect("text" in changed && services(changed.text)).toEqual([
      motion,
      { name: "shell", api: "rdk:service:shell", model: "rdk:builtin:builtin" },
    ]);
  });

  it("starts the list of services when there is none", () => {
    const changed = addShellService(config([MOTOR]));

    expect("text" in changed && services(changed.text)).toEqual([
      { name: "shell", api: "rdk:service:shell", model: "rdk:builtin:builtin" },
    ]);
  });

  it("names it apart from a part already called shell", () => {
    const changed = addShellService(config([{ ...MOTOR, name: "shell" }]));

    expect("text" in changed && services(changed.text)).toEqual([
      expect.objectContaining({ name: "shell-1" }),
    ]);
  });

  it("refuses a second shell, saying which is there, as either form writes it", () => {
    for (const entry of [
      { name: "term", api: "rdk:service:shell", model: "rdk:builtin:builtin" },
      { name: "term", type: "shell", model: "builtin" },
    ]) {
      expect(addShellService(config([], { services: [entry] }))).toEqual({
        problem:
          "The configuration has a shell service already, term; see whether it failed to start",
      });
    }
  });

  it("keeps the file's indentation and last line break", () => {
    const changed = addShellService(config([]));

    expect("text" in changed && changed.text).toMatch(/\n {2}"services": \[\n/);
    expect("text" in changed && changed.text.endsWith("}\n")).toBe(true);
  });

  it("refuses a file that is not a configuration", () => {
    expect(addShellService("{")).toEqual({
      problem: expect.stringContaining("Fix the file first"),
    });
  });
});
