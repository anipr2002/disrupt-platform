/**
 * The rules of Teleop, free of React: Foxglove's settings, the `Twist` held buttons
 * make, and the type to publish it as.
 */

/** A field of a `Twist`, as Foxglove's Teleop names it. */
export type TwistField =
  | "linear-x"
  | "linear-y"
  | "linear-z"
  | "angular-x"
  | "angular-y"
  | "angular-z";

export const TWIST_FIELDS: readonly TwistField[] = [
  "linear-x",
  "linear-y",
  "linear-z",
  "angular-x",
  "angular-y",
  "angular-z",
];

/** What one direction's button sets. */
export interface TeleopButton {
  field: TwistField;
  value: number;
}

/** Foxglove's settings for its Teleop panel. */
export interface TeleopConfig {
  topic?: string;
  /** Messages a second while a button is held. */
  publishRate: number;
  upButton: TeleopButton;
  downButton: TeleopButton;
  leftButton: TeleopButton;
  rightButton: TeleopButton;
}

export type Direction = "up" | "down" | "left" | "right";

export const DIRECTIONS: readonly Direction[] = ["up", "down", "left", "right"];

/** The button of `direction` in `config`. */
export function buttonOf(
  config: TeleopConfig,
  direction: Direction,
): TeleopButton {
  return config[`${direction}Button`];
}

/** The arrow key of each direction. */
export const KEYS: Readonly<Record<string, Direction>> = {
  ArrowUp: "up",
  ArrowDown: "down",
  ArrowLeft: "left",
  ArrowRight: "right",
};

export interface Twist {
  linear: { x: number; y: number; z: number };
  angular: { x: number; y: number; z: number };
}

export const ZERO: Twist = {
  linear: { x: 0, y: 0, z: 0 },
  angular: { x: 0, y: 0, z: 0 },
};

/** The `Twist` the held directions make: each button's value added into its field. */
export function twistOf(
  config: TeleopConfig,
  held: ReadonlySet<Direction>,
): Twist {
  const twist: Twist = {
    linear: { ...ZERO.linear },
    angular: { ...ZERO.angular },
  };
  for (const direction of held) {
    const { field, value } = buttonOf(config, direction);
    const [part, axis] = field.split("-") as [
      "linear" | "angular",
      "x" | "y" | "z",
    ];
    if (Number.isFinite(value)) twist[part][axis] += value;
  }
  return twist;
}

/** The non-zero parts of a twist, for saying what is sent: `linear.x 1, angular.z -1`. */
export function twistWords(twist: Twist): string {
  const parts: string[] = [];
  for (const part of ["linear", "angular"] as const) {
    for (const axis of ["x", "y", "z"] as const) {
      const value = twist[part][axis];
      if (value !== 0) parts.push(`${part}.${axis} ${value}`);
    }
  }
  return parts.join(", ");
}

/**
 * The type to publish a `Twist` as: the topic's own type when the source offers it,
 * else ROS 2's name where the source's types are ROS 2's, else ROS 1's.
 */
export function twistSchema(
  topic: string,
  topics: readonly { name: string; schemaName: string }[],
): string {
  const offered = topics.find((t) => t.name === topic);
  if (offered?.schemaName) return offered.schemaName;
  const ros2 = topics.some((t) => t.schemaName.includes("/msg/"));
  return ros2 ? "geometry_msgs/msg/Twist" : "geometry_msgs/Twist";
}

/** The least and most messages a second. */
export const RATE_LEAST = 0.1;
export const RATE_MOST = 100;

/** The time between messages at `rate`, kept within the rates allowed. */
export function periodMs(rate: number): number {
  const safe = Number.isFinite(rate) ? rate : 1;
  return 1000 / Math.min(RATE_MOST, Math.max(RATE_LEAST, safe));
}

/** The fields some button sets, in a `Twist`'s order: what the panel says it sends. */
export function drivenFields(config: TeleopConfig): TwistField[] {
  const set = new Set(DIRECTIONS.map((d) => buttonOf(config, d)?.field));
  return TWIST_FIELDS.filter((field) => set.has(field));
}
