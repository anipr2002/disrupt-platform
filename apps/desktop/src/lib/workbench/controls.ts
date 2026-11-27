/**
 * Rules for the control panel: which components it can drive, what can be asked of
 * each kind, how typed values become a command, and what the panel says while one
 * runs. Kept free of React so they can be tested.
 */

import type {
  Command,
  MachineResource,
  SignalInfo,
} from "@/lib/datalink/client";
import { componentsOf, kindOf } from "./machine";

/** Kinds of component the panel has controls for. Any other gets DoCommand alone. */
export type MoverKind =
  | "motor"
  | "servo"
  | "base"
  | "gripper"
  | "arm"
  | "gantry"
  | "switch"
  | "button"
  | "board"
  | "input controller";

const KINDS: readonly MoverKind[] = [
  "motor",
  "servo",
  "base",
  "gripper",
  "arm",
  "gantry",
  "switch",
  "button",
  "board",
  "input controller",
];

/** Kinds that move, and so have a Stop of their own. */
const STOPPABLE: readonly MoverKind[] = [
  "motor",
  "servo",
  "base",
  "gripper",
  "arm",
  "gantry",
];

/** Whether a component of `kind` can be stopped on its own. */
export function canStop(kind: MoverKind): boolean {
  return STOPPABLE.includes(kind);
}

/** One value to type, with the unit it is typed in. */
export interface Field {
  key: string;
  label: string;
  unit: string;
  /** What the field holds before anything is typed. */
  initial: string;
  /** Typed as words, such as a board's pin name, rather than as a number. */
  text?: boolean;
  /** The signal, within the component, that says what the value is now. */
  signal?: string;
}

/** One button of a mode that has more than one, such as a pin's high and low. */
export interface Choice {
  id: string;
  label: string;
}

/** One thing a kind of component can be asked to do. */
export interface Mode {
  id: string;
  /** Its name among the kind's modes. */
  label: string;
  /** What its button says. */
  action: string;
  fields: Field[];
  /** Buttons that each send the mode a different way, in place of one action. */
  choices?: Choice[];
}

const field = (
  key: string,
  label: string,
  unit: string,
  initial: string,
  extra: Partial<Field> = {},
): Field => ({ key, label, unit, initial, ...extra });

const pin = field("pin", "Pin", "", "", { text: true });

/** One of an input controller's buttons or axes, as the controller names it. */
const control = (initial: string) =>
  field("control", "Control", "", initial, { text: true });

/** The fields of an arm's pose, each filled from the signal that reads it. */
const POSE: Field[] = [
  field("x", "X", "mm", "", { signal: "end/x" }),
  field("y", "Y", "mm", "", { signal: "end/y" }),
  field("z", "Z", "mm", "", { signal: "end/z" }),
  field("o_x", "Points X", "", "", { signal: "end/o_x" }),
  field("o_y", "Points Y", "", "", { signal: "end/o_y" }),
  field("o_z", "Points Z", "", "", { signal: "end/o_z" }),
  field("theta", "Turned", "°", "", { signal: "end/theta" }),
];

/**
 * What each kind can be asked to do, the safest first. Starting values are small, so
 * a press without typing moves the robot gently. An arm's fields are its joints, which
 * are only known once it is connected; see `armFields`.
 */
export const MODES: Record<MoverKind, Mode[]> = {
  motor: [
    {
      id: "power",
      label: "Power",
      action: "Set power",
      fields: [field("power", "Power", "%", "20")],
    },
    {
      id: "go_for",
      label: "Turn",
      action: "Turn",
      fields: [
        field("revolutions", "Turns", "rev", "1"),
        field("rpm", "Speed", "rpm", "60"),
      ],
    },
    {
      id: "go_to",
      label: "Go to",
      action: "Go to",
      fields: [
        field("position", "Position", "rev", "0"),
        field("rpm", "Speed", "rpm", "60"),
      ],
    },
    {
      id: "rpm",
      label: "Speed",
      action: "Set speed",
      fields: [field("rpm", "Speed", "rpm", "30")],
    },
  ],
  servo: [
    {
      id: "move",
      label: "Move",
      action: "Move",
      fields: [field("angle", "Angle", "°", "90")],
    },
  ],
  base: [
    {
      id: "velocity",
      label: "Drive",
      action: "Drive",
      fields: [
        field("linear", "Forwards", "mm/s", "100"),
        field("angular", "Turning left", "°/s", "0"),
      ],
    },
    {
      id: "straight",
      label: "Straight",
      action: "Move",
      fields: [
        field("distance", "Distance", "mm", "100"),
        field("speed", "Speed", "mm/s", "100"),
      ],
    },
    {
      id: "spin",
      label: "Spin",
      action: "Spin",
      fields: [
        field("angle", "Angle left", "°", "90"),
        field("speed", "Speed", "°/s", "45"),
      ],
    },
    {
      id: "power",
      label: "Power",
      action: "Set power",
      fields: [
        field("linear", "Forwards", "%", "20"),
        field("angular", "Turning left", "%", "0"),
      ],
    },
  ],
  gripper: [
    { id: "open", label: "Open", action: "Open", fields: [] },
    { id: "grab", label: "Grab", action: "Grab", fields: [] },
  ],
  arm: [
    { id: "joints", label: "Joints", action: "Move joints", fields: [] },
    { id: "pose", label: "Pose", action: "Move to pose", fields: POSE },
  ],
  gantry: [
    { id: "move", label: "Move", action: "Move", fields: [] },
    { id: "home", label: "Home", action: "Home", fields: [] },
  ],
  switch: [
    {
      id: "set",
      label: "Set",
      action: "Set",
      fields: [field("position", "Position", "", "0")],
    },
  ],
  button: [{ id: "push", label: "Push", action: "Push", fields: [] }],
  board: [
    {
      id: "digital",
      label: "Digital",
      action: "Set",
      fields: [pin],
      choices: [
        { id: "high", label: "Set high" },
        { id: "low", label: "Set low" },
      ],
    },
    {
      id: "pwm",
      label: "PWM",
      action: "Set duty",
      fields: [pin, field("duty", "Duty", "%", "50")],
    },
    {
      id: "frequency",
      label: "Frequency",
      action: "Set frequency",
      fields: [pin, field("hz", "Frequency", "Hz", "1000")],
    },
    {
      id: "analog",
      label: "Analog",
      action: "Write",
      fields: [pin, field("value", "Value", "", "0")],
    },
  ],
  // An event made up here reaches whatever listens to the controller, as if the
  // control had been used.
  "input controller": [
    {
      id: "button",
      label: "Button",
      action: "Press",
      fields: [control("ButtonSouth")],
      choices: [
        { id: "press", label: "Press" },
        { id: "release", label: "Release" },
      ],
    },
    {
      id: "axis",
      label: "Axis",
      action: "Move axis",
      fields: [control("AbsoluteX"), field("value", "Value", "", "0")],
    },
  ],
};

/** The kind of `resource` if the panel has controls for it. */
export function moverKind(resource: MachineResource): MoverKind | null {
  const kind = kindOf(resource.api);
  return (KINDS as readonly string[]).includes(kind)
    ? (kind as MoverKind)
    : null;
}

/**
 * What can be asked of `resource`: its kind's modes, except that an arm whose driver
 * refuses every move (a humanoid's body) offers none, and an arm this app paces offers
 * its joints alone, since an end pose would go to its driver, which would reach it at
 * whatever speed it likes. The engine refuses both all the same.
 */
export function modesOf(resource: MachineResource): Mode[] {
  const kind = moverKind(resource);
  if (!kind) return [];
  if (kind !== "arm") return MODES[kind];
  if (resource.readOnly) return [];
  if (resource.pacing === "paced")
    return MODES.arm.filter((mode) => mode.id === "joints");
  return MODES.arm;
}

/** What the panel says of how an arm moves, when that is not what one expects. */
export function armNote(resource: MachineResource): string | null {
  if (moverKind(resource) !== "arm") return null;
  if (resource.readOnly)
    return "Only says where its joints are. Its driver refuses every move.";
  if (resource.pacing === "paced")
    return "Its driver ignores speed limits, so Disrupt sends each move in small steps, no faster than the machine's limit.";
  return null;
}

/** The arms whose drivers refuse every move, by name. */
export function readOnlyArms(resources: readonly MachineResource[]): string[] {
  return resources
    .filter((r) => moverKind(r) === "arm" && r.readOnly)
    .map((r) => r.name);
}

/** The arms this app sends small steps, since their drivers ignore the speed limit. */
export function pacedArms(resources: readonly MachineResource[]): string[] {
  return resources
    .filter((r) => moverKind(r) === "arm" && r.pacing === "paced")
    .map((r) => r.name);
}

/** The components the panel can drive, in the order the machine lists them. */
export function moversOf(
  resources: readonly MachineResource[],
): MachineResource[] {
  return componentsOf(resources).filter((r) => moverKind(r) !== null);
}

/**
 * Every component the panel lists: those it has controls for first, then the rest,
 * which take DoCommand alone. Each part keeps the order the machine lists them in.
 */
export function controllableOf(
  resources: readonly MachineResource[],
): MachineResource[] {
  const all = componentsOf(resources);
  return [
    ...all.filter((r) => moverKind(r) !== null),
    ...all.filter((r) => moverKind(r) === null),
  ];
}

/** An arm's joint signals, `<arm>/joint0` onwards, in order from its base. */
export function armJoints(
  signals: readonly SignalInfo[],
  arm: string,
): SignalInfo[] {
  return numbered(signals, arm, "joint");
}

/** One field per joint, in the unit the arm reports it in. */
export function armFields(joints: readonly SignalInfo[]): Field[] {
  return joints.map((joint, i) =>
    field(`joint${i}`, `Joint ${i}`, joint.unit, "", { signal: `joint${i}` }),
  );
}

/** A component's numbered signals, `<component>/<stem>0` onwards, in order. */
export function numbered(
  signals: readonly SignalInfo[],
  component: string,
  stem: string,
): SignalInfo[] {
  const prefix = `${component}/${stem}`;
  const index = (signal: SignalInfo) =>
    Number(signal.name.slice(prefix.length));
  return signals
    .filter(
      (signal) =>
        signal.name.startsWith(prefix) &&
        /^\d+$/.test(signal.name.slice(prefix.length)),
    )
    .sort((a, b) => index(a) - index(b));
}

/** One field per gantry axis, then one speed for them all. */
export function gantryFields(axes: readonly SignalInfo[]): Field[] {
  if (axes.length === 0) return [];
  return [
    ...axes.map((_, i) =>
      field(`axis${i}`, `Axis ${i}`, "mm", "", { signal: `axis${i}` }),
    ),
    field("speed", "Speed", "mm/s", "50"),
  ];
}

/**
 * The fields `mode` of `kind` needs on this machine. Joints and axes are only known
 * from the component's signals, so those are learned from `signals`.
 */
export function fieldsFor(
  kind: MoverKind,
  mode: Mode,
  signals: readonly SignalInfo[],
  component: string,
): Field[] {
  if (kind === "arm" && mode.id === "joints") {
    return armFields(numbered(signals, component, "joint"));
  }
  if (kind === "gantry" && mode.id === "move") {
    return gantryFields(numbered(signals, component, "axis"));
  }
  return mode.fields;
}

/** A typed number, allowing the typographic minus. Null when it is not one. */
export function readNumber(typed: string): number | null {
  const text = typed.trim().replace(/^[−–]/, "-");
  if (text === "" || !/^[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?$/i.test(text)) {
    return null;
  }
  return Number(text);
}

type Built = { command: Command } | { problem: string };

/**
 * The command `mode` of `kind` asks for, from the values typed into its fields, or
 * what is wrong with them. `fields` are the mode's fields, which for an arm are its
 * joints. `choice` is the button pressed, for a mode with more than one.
 */
export function commandFor(
  kind: MoverKind,
  mode: string,
  fields: readonly Field[],
  values: Readonly<Record<string, string>>,
  choice?: string,
): Built {
  const numbers: Record<string, number> = {};
  const words: Record<string, string> = {};
  for (const f of fields) {
    const typed = values[f.key] ?? f.initial;
    if (f.text) {
      if (typed.trim() === "") return { problem: `${f.label} is needed` };
      words[f.key] = typed.trim();
      continue;
    }
    const value = readNumber(typed);
    if (value === null) return { problem: `${f.label} needs a number` };
    numbers[f.key] = value;
  }
  const n = (key: string) => numbers[key];
  const percent = (key: string, label: string): Built | number => {
    const value = n(key);
    return value < -100 || value > 100
      ? { problem: `${label} goes from −100 to 100 %` }
      : value / 100;
  };
  const whole = (key: string, label: string, unit: string): string | null =>
    Number.isInteger(n(key)) ? null : `${label} must be whole ${unit}`;

  switch (`${kind}:${mode}`) {
    case "motor:power": {
      const power = percent("power", "Power");
      if (typeof power !== "number") return power;
      return { command: { do: "motor_power", power } };
    }
    case "motor:go_for":
      return {
        command: {
          do: "motor_go_for",
          rpm: n("rpm"),
          revolutions: n("revolutions"),
        },
      };
    case "motor:go_to":
      return {
        command: { do: "motor_go_to", rpm: n("rpm"), position: n("position") },
      };
    case "motor:rpm":
      return { command: { do: "motor_rpm", rpm: n("rpm") } };
    case "servo:move": {
      const angle = n("angle");
      if (!Number.isInteger(angle) || angle < 0) {
        return { problem: "Angle must be whole degrees, 0 or more" };
      }
      return { command: { do: "servo_move", angle } };
    }
    case "base:velocity":
      return {
        command: {
          do: "base_velocity",
          linear: n("linear"),
          angular: n("angular"),
        },
      };
    case "base:power": {
      const linear = percent("linear", "Forwards");
      if (typeof linear !== "number") return linear;
      const angular = percent("angular", "Turning left");
      if (typeof angular !== "number") return angular;
      return { command: { do: "base_power", linear, angular } };
    }
    case "base:straight": {
      const problem = whole("distance", "Distance", "millimetres");
      if (problem) return { problem };
      return {
        command: {
          do: "base_straight",
          distance: n("distance"),
          speed: n("speed"),
        },
      };
    }
    case "base:spin":
      return {
        command: { do: "base_spin", angle: n("angle"), speed: n("speed") },
      };
    case "gripper:open":
      return { command: { do: "gripper_open" } };
    case "gripper:grab":
      return { command: { do: "gripper_grab" } };
    case "arm:joints":
      if (fields.length === 0) {
        return { problem: "No joint positions have been read from this arm" };
      }
      return {
        command: {
          do: "arm_joints",
          positions: fields.map((f) => n(f.key)),
        },
      };
    case "arm:pose":
      if (n("o_x") === 0 && n("o_y") === 0 && n("o_z") === 0) {
        return { problem: "The direction it points cannot be all zeros" };
      }
      return {
        command: {
          do: "arm_pose",
          x: n("x"),
          y: n("y"),
          z: n("z"),
          o_x: n("o_x"),
          o_y: n("o_y"),
          o_z: n("o_z"),
          theta: n("theta"),
        },
      };
    case "gantry:move": {
      const axes = fields.filter((f) => f.key.startsWith("axis"));
      if (axes.length === 0) {
        return { problem: "No axis positions have been read from this gantry" };
      }
      if (n("speed") <= 0) return { problem: "Speed must be above 0 mm/s" };
      return {
        command: {
          do: "gantry_move",
          positions: axes.map((f) => n(f.key)),
          speeds: axes.map(() => n("speed")),
        },
      };
    }
    case "gantry:home":
      return { command: { do: "gantry_home" } };
    case "switch:set": {
      const position = n("position");
      if (!Number.isInteger(position) || position < 0) {
        return { problem: "Position must be a whole number, 0 or more" };
      }
      return { command: { do: "switch_set", position } };
    }
    case "button:push":
      return { command: { do: "button_push" } };
    case "board:digital":
      if (choice !== "high" && choice !== "low") {
        return { problem: "Choose high or low" };
      }
      return {
        command: { do: "board_gpio", pin: words.pin, high: choice === "high" },
      };
    case "board:pwm": {
      const duty = n("duty");
      if (duty < 0 || duty > 100) {
        return { problem: "Duty goes from 0 to 100 %" };
      }
      return { command: { do: "board_pwm", pin: words.pin, duty: duty / 100 } };
    }
    case "board:frequency": {
      const hz = n("hz");
      if (!Number.isInteger(hz) || hz <= 0) {
        return { problem: "Frequency must be whole hertz, above 0" };
      }
      return { command: { do: "board_pwm_frequency", pin: words.pin, hz } };
    }
    case "board:analog": {
      const value = n("value");
      if (!Number.isInteger(value)) {
        return { problem: "Value must be a whole number" };
      }
      return { command: { do: "board_analog_write", pin: words.pin, value } };
    }
    case "input controller:button":
      if (choice !== "press" && choice !== "release") {
        return { problem: "Choose press or release" };
      }
      return {
        command: {
          do: "input_event",
          control: words.control,
          event: choice === "press" ? "ButtonPress" : "ButtonRelease",
          value: choice === "press" ? 1 : 0,
        },
      };
    case "input controller:axis": {
      const value = n("value");
      if (value < -1 || value > 1) {
        return { problem: "Value goes from −1 to 1" };
      }
      return {
        command: {
          do: "input_event",
          control: words.control,
          event: "PositionChangeAbs",
          value,
        },
      };
    }
    default:
      return { problem: `A ${kind} cannot ${mode}` };
  }
}

/** The method viam-server calls a command, which is how Viam's documentation names it. */
export function methodOf(command: Command): string {
  switch (command.do) {
    case "stop":
      return "Stop";
    case "motor_power":
    case "base_power":
      return "SetPower";
    case "motor_go_for":
      return "GoFor";
    case "motor_go_to":
      return "GoTo";
    case "motor_rpm":
      return "SetRPM";
    case "servo_move":
      return "Move";
    case "base_velocity":
      return "SetVelocity";
    case "base_straight":
      return "MoveStraight";
    case "base_spin":
      return "Spin";
    case "gripper_open":
      return "Open";
    case "gripper_grab":
      return "Grab";
    case "arm_joints":
      return "MoveToJointPositions";
    case "arm_pose":
    case "gantry_move":
      return "MoveToPosition";
    case "gantry_home":
      return "Home";
    case "switch_set":
      return "SetPosition";
    case "button_push":
      return "Push";
    case "board_gpio":
      return "SetGPIO";
    case "board_pwm":
      return "SetPWM";
    case "board_pwm_frequency":
      return "SetPWMFrequency";
    case "board_analog_write":
      return "WriteAnalog";
    case "input_event":
      return "TriggerEvent";
  }
}

/**
 * The JSON object typed for a DoCommand, or what is wrong with it. DoCommand takes an
 * object and nothing else.
 */
export function readDoCommand(
  typed: string,
): { command: Record<string, unknown> } | { problem: string } {
  let parsed: unknown;
  try {
    parsed = JSON.parse(typed);
  } catch {
    return { problem: "DoCommand needs JSON" };
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return { problem: "DoCommand takes a JSON object, in braces" };
  }
  return { command: parsed as Record<string, unknown> };
}

/** Where the last command sent to one component stands. */
export type Run =
  | { state: "running"; method: string; token: number }
  | { state: "done"; method: string; ms: number; holding: boolean | null }
  | { state: "failed"; method: string; message: string }
  | { state: "stopped" };

/** A duration as people read it off a stopwatch: "0.42 s", "12.5 s", "3 min 05 s". */
export function seconds(ms: number): string {
  if (ms < 10_000) return `${(ms / 1000).toFixed(2)} s`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} s`;
  const whole = Math.round(ms / 1000);
  return `${Math.floor(whole / 60)} min ${String(whole % 60).padStart(2, "0")} s`;
}

/** What the panel says about a run: the words, and whether it is news or trouble. */
export function describeRun(run: Run): {
  words: string;
  tone: "live" | "quiet" | "trouble";
} {
  switch (run.state) {
    case "running":
      return { words: `Running ${run.method}…`, tone: "live" };
    case "done": {
      const held =
        run.holding === null
          ? ""
          : run.holding
            ? ", holding something"
            : ", holding nothing";
      return {
        words: `${run.method} finished after ${seconds(run.ms)}${held}`,
        tone: "quiet",
      };
    }
    case "failed":
      return { words: `${run.method} failed: ${run.message}`, tone: "trouble" };
    case "stopped":
      return { words: "Stopped", tone: "quiet" };
  }
}
