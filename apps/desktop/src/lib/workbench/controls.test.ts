import { describe, expect, it } from "vitest";
import type { MachineResource, SignalInfo } from "@/lib/datalink/client";
import {
  armFields,
  armJoints,
  commandFor,
  describeRun,
  type Field,
  MODES,
  type MoverKind,
  methodOf,
  moversOf,
  readNumber,
  seconds,
} from "./controls";

const resource = (api: string, name: string): MachineResource => ({
  api,
  name,
  plotted: true,
  problem: null,
});

const signal = (name: string, unit = "°"): SignalInfo => ({
  id: 0,
  name,
  unit,
  source: "bench:8080",
});

/** The command a mode asks for, with `values` typed over its starting values. */
function build(
  kind: MoverKind,
  mode: string,
  values: Record<string, string> = {},
  fields?: Field[],
) {
  const found = MODES[kind].find((m) => m.id === mode);
  if (!found) throw new Error(`no ${kind} mode ${mode}`);
  return commandFor(kind, mode, fields ?? found.fields, values);
}

describe("moversOf", () => {
  it("keeps the components the panel can drive, in order", () => {
    const movers = moversOf([
      resource("rdk:component:camera", "cam"),
      resource("rdk:component:motor", "left"),
      resource("rdk:component:sensor", "temp"),
      resource("rdk:component:base", "rover"),
      resource("rdk:service:motion", "builtin"),
    ]);

    expect(movers.map((m) => m.name)).toEqual(["left", "rover"]);
  });

  it("leaves out a service even when its kind sounds like a mover", () => {
    expect(moversOf([resource("acme:service:arm", "planner")])).toEqual([]);
  });
});

describe("armJoints", () => {
  it("finds an arm's joints in order from its base, past joint 9", () => {
    const joints = armJoints(
      [
        signal("arm/joint10"),
        signal("arm/joint2"),
        signal("arm/joint0"),
        signal("other/joint1"),
        signal("arm/jointless"),
      ],
      "arm",
    );

    expect(joints.map((j) => j.name)).toEqual([
      "arm/joint0",
      "arm/joint2",
      "arm/joint10",
    ]);
  });

  it("names each joint's field by its place, in the joint's unit", () => {
    const fields = armFields([
      signal("arm/joint0"),
      signal("arm/joint1", "mm"),
    ]);

    expect(fields.map((f) => [f.label, f.unit])).toEqual([
      ["Joint 0", "°"],
      ["Joint 1", "mm"],
    ]);
  });
});

describe("readNumber", () => {
  it.each([
    ["12", 12],
    [" -3.5 ", -3.5],
    ["−40", -40],
    [".5", 0.5],
    ["1e3", 1000],
  ])("reads %j as %d", (typed, value) => {
    expect(readNumber(typed)).toBe(value);
  });

  it.each([
    "",
    "abc",
    "1,5",
    "--2",
    "12 rpm",
    "Infinity",
  ])("refuses %j", (typed) => {
    expect(readNumber(typed)).toBeNull();
  });
});

describe("commandFor", () => {
  it("sends a motor's power as a share of full power", () => {
    expect(build("motor", "power", { power: "-35" })).toEqual({
      command: { do: "motor_power", power: -0.35 },
    });
  });

  it("refuses power beyond full", () => {
    expect(build("motor", "power", { power: "120" })).toEqual({
      problem: "Power goes from −100 to 100 %",
    });
  });

  it("uses a field's starting value when nothing was typed", () => {
    expect(build("motor", "go_for")).toEqual({
      command: { do: "motor_go_for", rpm: 60, revolutions: 1 },
    });
  });

  it("names the field that is not a number", () => {
    expect(build("motor", "go_to", { rpm: "fast" })).toEqual({
      problem: "Speed needs a number",
    });
  });

  it("sends a motor to a position", () => {
    expect(build("motor", "go_to", { position: "2.5", rpm: "30" })).toEqual({
      command: { do: "motor_go_to", rpm: 30, position: 2.5 },
    });
  });

  it("runs a motor at a speed", () => {
    expect(build("motor", "rpm", { rpm: "−10" })).toEqual({
      command: { do: "motor_rpm", rpm: -10 },
    });
  });

  it("moves a servo to whole degrees", () => {
    expect(build("servo", "move", { angle: "45" })).toEqual({
      command: { do: "servo_move", angle: 45 },
    });
  });

  it.each(["45.5", "-1"])("refuses a servo angle of %s", (angle) => {
    expect(build("servo", "move", { angle })).toEqual({
      problem: "Angle must be whole degrees, 0 or more",
    });
  });

  it("drives a base at a velocity", () => {
    expect(build("base", "velocity", { linear: "-50", angular: "10" })).toEqual(
      { command: { do: "base_velocity", linear: -50, angular: 10 } },
    );
  });

  it("drives a base at a share of full power", () => {
    expect(build("base", "power", { linear: "50", angular: "-25" })).toEqual({
      command: { do: "base_power", linear: 0.5, angular: -0.25 },
    });
  });

  it("refuses base turning power beyond full", () => {
    expect(build("base", "power", { angular: "-101" })).toEqual({
      problem: "Turning left goes from −100 to 100 %",
    });
  });

  it("moves a base straight by whole millimetres", () => {
    expect(build("base", "straight", { distance: "-300" })).toEqual({
      command: { do: "base_straight", distance: -300, speed: 100 },
    });
  });

  it("refuses part of a millimetre", () => {
    expect(build("base", "straight", { distance: "10.5" })).toEqual({
      problem: "Distance must be whole millimetres",
    });
  });

  it("spins a base", () => {
    expect(build("base", "spin", { angle: "-90", speed: "30" })).toEqual({
      command: { do: "base_spin", angle: -90, speed: 30 },
    });
  });

  it("opens and closes a gripper", () => {
    expect([build("gripper", "open"), build("gripper", "grab")]).toEqual([
      { command: { do: "gripper_open" } },
      { command: { do: "gripper_grab" } },
    ]);
  });

  it("moves an arm's joints in order", () => {
    const fields = armFields([signal("arm/joint0"), signal("arm/joint1")]);

    expect(
      build("arm", "joints", { joint0: "10", joint1: "-20.5" }, fields),
    ).toEqual({ command: { do: "arm_joints", positions: [10, -20.5] } });
  });

  it("asks for every joint of an arm", () => {
    const fields = armFields([signal("arm/joint0"), signal("arm/joint1")]);

    expect(build("arm", "joints", { joint0: "10" }, fields)).toEqual({
      problem: "Joint 1 needs a number",
    });
  });

  it("says when an arm's joints are not known yet", () => {
    expect(build("arm", "joints", {}, [])).toEqual({
      problem: "No joint positions have been read from this arm",
    });
  });
});

describe("methodOf", () => {
  it("names commands as viam-server does", () => {
    expect([
      methodOf({ do: "motor_go_for", rpm: 1, revolutions: 1 }),
      methodOf({ do: "base_power", linear: 0, angular: 0 }),
      methodOf({ do: "arm_joints", positions: [] }),
    ]).toEqual(["GoFor", "SetPower", "MoveToJointPositions"]);
  });
});

describe("seconds", () => {
  it.each([
    [420, "0.42 s"],
    [9_994, "9.99 s"],
    [12_345, "12.3 s"],
    [185_000, "3 min 05 s"],
  ])("writes %d ms as %s", (ms, words) => {
    expect(seconds(ms)).toBe(words);
  });
});

describe("describeRun", () => {
  it("says what is running", () => {
    expect(
      describeRun({ state: "running", method: "GoFor", token: 1 }),
    ).toEqual({ words: "Running GoFor…", tone: "live" });
  });

  it("says how long a command took", () => {
    expect(
      describeRun({ state: "done", method: "GoFor", ms: 2130, holding: null })
        .words,
    ).toBe("GoFor finished after 2.13 s");
  });

  it("says whether a gripper closed on something", () => {
    expect(
      describeRun({ state: "done", method: "Grab", ms: 50, holding: false })
        .words,
    ).toBe("Grab finished after 0.05 s, holding nothing");
  });

  it("says why a command failed, as trouble", () => {
    expect(
      describeRun({ state: "failed", method: "Spin", message: "no power" }),
    ).toEqual({ words: "Spin failed: no power", tone: "trouble" });
  });
});
