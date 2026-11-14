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

/** Kinds of component the panel can drive. */
export type MoverKind = "motor" | "servo" | "base" | "gripper" | "arm";

const KINDS: readonly MoverKind[] = [
  "motor",
  "servo",
  "base",
  "gripper",
  "arm",
];

/** One number to type, with the unit it is typed in. */
export interface Field {
  key: string;
  label: string;
  unit: string;
  /** What the field holds before anything is typed. */
  initial: string;
}

/** One thing a kind of component can be asked to do. */
export interface Mode {
  id: string;
  /** Its name among the kind's modes. */
  label: string;
  /** What its button says. */
  action: string;
  fields: Field[];
}

const field = (
  key: string,
  label: string,
  unit: string,
  initial: string,
): Field => ({ key, label, unit, initial });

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
  arm: [{ id: "joints", label: "Joints", action: "Move joints", fields: [] }],
};

/** The kind of `resource` if the panel can drive it. */
export function moverKind(resource: MachineResource): MoverKind | null {
  const kind = kindOf(resource.api);
  return (KINDS as readonly string[]).includes(kind)
    ? (kind as MoverKind)
    : null;
}

/** The components the panel can drive, in the order the machine lists them. */
export function moversOf(
  resources: readonly MachineResource[],
): MachineResource[] {
  return componentsOf(resources).filter((r) => moverKind(r) !== null);
}

/** An arm's joint signals, `<arm>/joint0` onwards, in order from its base. */
export function armJoints(
  signals: readonly SignalInfo[],
  arm: string,
): SignalInfo[] {
  const prefix = `${arm}/joint`;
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

/** One field per joint, in the unit the arm reports it in. */
export function armFields(joints: readonly SignalInfo[]): Field[] {
  return joints.map((joint, i) =>
    field(`joint${i}`, `Joint ${i}`, joint.unit, ""),
  );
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
 * joints.
 */
export function commandFor(
  kind: MoverKind,
  mode: string,
  fields: readonly Field[],
  values: Readonly<Record<string, string>>,
): Built {
  const numbers: Record<string, number> = {};
  for (const f of fields) {
    const value = readNumber(values[f.key] ?? f.initial);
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
  }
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
