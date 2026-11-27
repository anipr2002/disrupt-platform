import { describe, expect, it } from "vitest";
import type { MachineResource, SignalInfo } from "@/lib/datalink/client";
import {
  armFields,
  armJoints,
  armNote,
  canStop,
  commandFor,
  controllableOf,
  describeRun,
  type Field,
  fieldsFor,
  gantryFields,
  MODES,
  type MoverKind,
  methodOf,
  modesOf,
  moversOf,
  pacedArms,
  readDoCommand,
  readNumber,
  readOnlyArms,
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
  choice?: string,
) {
  const found = MODES[kind].find((m) => m.id === mode);
  if (!found) throw new Error(`no ${kind} mode ${mode}`);
  return commandFor(kind, mode, fields ?? found.fields, values, choice);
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

describe("commandFor, the newer kinds", () => {
  const pose = {
    x: "300",
    y: "-20",
    z: "150",
    o_x: "0",
    o_y: "0",
    o_z: "1",
    theta: "45",
  };

  it("moves the end of an arm to a pose", () => {
    expect(build("arm", "pose", pose)).toEqual({
      command: {
        do: "arm_pose",
        x: 300,
        y: -20,
        z: 150,
        o_x: 0,
        o_y: 0,
        o_z: 1,
        theta: 45,
      },
    });
  });

  it("refuses a pose that points nowhere", () => {
    expect(build("arm", "pose", { ...pose, o_z: "0" })).toEqual({
      problem: "The direction it points cannot be all zeros",
    });
  });

  it("moves a gantry's axes at one speed", () => {
    const fields = gantryFields([signal("g/axis0", "mm"), signal("g/axis1")]);

    expect(
      build(
        "gantry",
        "move",
        { axis0: "10", axis1: "20", speed: "40" },
        fields,
      ),
    ).toEqual({
      command: { do: "gantry_move", positions: [10, 20], speeds: [40, 40] },
    });
  });

  it("refuses a gantry speed of zero", () => {
    const fields = gantryFields([signal("g/axis0", "mm")]);

    expect(
      build("gantry", "move", { axis0: "10", speed: "0" }, fields),
    ).toEqual({ problem: "Speed must be above 0 mm/s" });
  });

  it("says when a gantry's axes are not known yet", () => {
    expect(build("gantry", "move", {}, [])).toEqual({
      problem: "No axis positions have been read from this gantry",
    });
  });

  it("homes a gantry and pushes a button", () => {
    expect([build("gantry", "home"), build("button", "push")]).toEqual([
      { command: { do: "gantry_home" } },
      { command: { do: "button_push" } },
    ]);
  });

  it("sets a switch to a whole position", () => {
    expect(build("switch", "set", { position: "2" })).toEqual({
      command: { do: "switch_set", position: 2 },
    });
    expect(build("switch", "set", { position: "1.5" })).toEqual({
      problem: "Position must be a whole number, 0 or more",
    });
  });

  it("sets a board's pin high or low by the button pressed", () => {
    expect([
      build("board", "digital", { pin: " 11 " }, undefined, "high"),
      build("board", "digital", { pin: "11" }, undefined, "low"),
    ]).toEqual([
      { command: { do: "board_gpio", pin: "11", high: true } },
      { command: { do: "board_gpio", pin: "11", high: false } },
    ]);
  });

  it("asks for a pin", () => {
    expect(build("board", "pwm", { pin: "" })).toEqual({
      problem: "Pin is needed",
    });
  });

  it("sends a duty cycle as a share of each cycle", () => {
    expect(build("board", "pwm", { pin: "12", duty: "25" })).toEqual({
      command: { do: "board_pwm", pin: "12", duty: 0.25 },
    });
    expect(build("board", "pwm", { pin: "12", duty: "120" })).toEqual({
      problem: "Duty goes from 0 to 100 %",
    });
  });

  it("sets a pin's frequency in whole hertz", () => {
    expect(build("board", "frequency", { pin: "12", hz: "800" })).toEqual({
      command: { do: "board_pwm_frequency", pin: "12", hz: 800 },
    });
    expect(build("board", "frequency", { pin: "12", hz: "0" })).toEqual({
      problem: "Frequency must be whole hertz, above 0",
    });
  });

  it("writes a whole value to an analog output", () => {
    expect(build("board", "analog", { pin: "out1", value: "512" })).toEqual({
      command: { do: "board_analog_write", pin: "out1", value: 512 },
    });
  });
});

describe("fieldsFor", () => {
  const signals = [
    signal("g/axis1", "mm"),
    signal("g/axis0", "mm"),
    signal("a/joint0"),
  ];

  it("learns a gantry's axes from its signals, then asks one speed", () => {
    const mode = MODES.gantry[0];

    expect(fieldsFor("gantry", mode, signals, "g").map((f) => f.key)).toEqual([
      "axis0",
      "axis1",
      "speed",
    ]);
  });

  it("fills an arm's pose from the signals that read its end", () => {
    const mode = MODES.arm[1];

    expect(
      fieldsFor("arm", mode, signals, "a")
        .map((f) => f.signal)
        .slice(0, 3),
    ).toEqual(["end/x", "end/y", "end/z"]);
  });
});

describe("commandFor, an input controller", () => {
  it("presses a button with a value of 1", () => {
    expect(
      build(
        "input controller",
        "button",
        { control: "ButtonEast" },
        undefined,
        "press",
      ),
    ).toEqual({
      command: {
        do: "input_event",
        control: "ButtonEast",
        event: "ButtonPress",
        value: 1,
      },
    });
  });

  it("releases a button with a value of 0", () => {
    expect(
      build("input controller", "button", {}, undefined, "release"),
    ).toEqual({
      command: {
        do: "input_event",
        control: "ButtonSouth",
        event: "ButtonRelease",
        value: 0,
      },
    });
  });

  it("moves an axis to the value typed", () => {
    expect(
      build("input controller", "axis", {
        control: "AbsoluteY",
        value: "−0.5",
      }),
    ).toEqual({
      command: {
        do: "input_event",
        control: "AbsoluteY",
        event: "PositionChangeAbs",
        value: -0.5,
      },
    });
  });

  it("refuses an axis beyond full", () => {
    expect(build("input controller", "axis", { value: "1.5" })).toEqual({
      problem: "Value goes from −1 to 1",
    });
  });

  it("needs a control named", () => {
    expect(
      build("input controller", "button", { control: " " }, undefined, "press"),
    ).toEqual({ problem: "Control is needed" });
  });
});

describe("controllableOf", () => {
  it("lists what it has controls for first, then the rest for DoCommand", () => {
    const listed = controllableOf([
      resource("rdk:component:sensor", "temp"),
      resource("rdk:component:switch", "relay"),
      resource("rdk:service:motion", "builtin"),
      resource("rdk:component:motor", "left"),
    ]).map((r) => r.name);

    expect(listed).toEqual(["relay", "left", "temp"]);
  });
});

describe("canStop", () => {
  it("gives a Stop to what moves and not to a switch or a board", () => {
    expect(
      (
        [
          "gantry",
          "arm",
          "switch",
          "button",
          "board",
          "input controller",
        ] as const
      ).map(canStop),
    ).toEqual([true, true, false, false, false, false]);
  });
});

describe("readDoCommand", () => {
  it("reads a JSON object", () => {
    expect(readDoCommand('{"ping": 1}')).toEqual({ command: { ping: 1 } });
  });

  it("refuses what is not JSON", () => {
    expect(readDoCommand("{ping}")).toEqual({
      problem: "DoCommand needs JSON",
    });
  });

  it("refuses JSON that is not an object", () => {
    expect(readDoCommand("[1]")).toEqual({
      problem: "DoCommand takes a JSON object, in braces",
    });
  });
});

describe("methodOf", () => {
  it("names commands as viam-server does", () => {
    expect([
      methodOf({ do: "motor_go_for", rpm: 1, revolutions: 1 }),
      methodOf({ do: "base_power", linear: 0, angular: 0 }),
      methodOf({ do: "arm_joints", positions: [] }),
      methodOf({ do: "gantry_move", positions: [], speeds: [] }),
      methodOf({ do: "board_gpio", pin: "1", high: true }),
      methodOf({ do: "input_event", control: "A", event: "B", value: 0 }),
    ]).toEqual([
      "GoFor",
      "SetPower",
      "MoveToJointPositions",
      "MoveToPosition",
      "SetGPIO",
      "TriggerEvent",
    ]);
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

describe("modesOf", () => {
  const arm = (more: Partial<MachineResource>): MachineResource => ({
    api: "rdk:component:arm",
    name: "arm",
    plotted: true,
    problem: null,
    ...more,
  });

  it("should offer an arm's joints and pose when its driver keeps to the limit", () => {
    expect(modesOf(arm({ pacing: "driver" })).map((m) => m.id)).toEqual([
      "joints",
      "pose",
    ]);
    expect(modesOf(arm({})).map((m) => m.id)).toEqual(["joints", "pose"]);
  });

  it("should offer a paced arm its joints alone", () => {
    expect(modesOf(arm({ pacing: "paced" })).map((m) => m.id)).toEqual([
      "joints",
    ]);
  });

  it("should offer nothing for an arm that refuses every move", () => {
    expect(modesOf(arm({ readOnly: true, pacing: "paced" }))).toEqual([]);
  });

  it("should say how a paced or read-only arm moves, and nothing otherwise", () => {
    expect(armNote(arm({ pacing: "paced" }))).toMatch(/small steps/);
    expect(armNote(arm({ readOnly: true }))).toMatch(/refuses every move/);
    expect(armNote(arm({ pacing: "driver" }))).toBeNull();
  });

  it("should list the arms that refuse every move", () => {
    expect(
      readOnlyArms([
        arm({ name: "body", readOnly: true }),
        arm({ name: "left-arm", pacing: "paced" }),
      ]),
    ).toEqual(["body"]);
  });

  it("should list the arms this app paces", () => {
    expect(
      pacedArms([
        arm({ name: "body", readOnly: true }),
        arm({ name: "left-arm", pacing: "paced" }),
        arm({ name: "ur5e", pacing: "driver" }),
      ]),
    ).toEqual(["left-arm"]);
  });
});
