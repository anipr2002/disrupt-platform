/**
 * Turns as a machine's configuration writes them. viam-server reads five forms
 * (RDK 1.16, `spatialmath/orientation_json.go`), each an `orientation` with a `type`
 * and a `value`:
 *
 * | type | value | unit |
 * |---|---|---|
 * | `ov_degrees` | `x`, `y`, `z`, `th` | the direction z points, then degrees about it |
 * | `ov_radians` | `x`, `y`, `z`, `th` | the same, in radians |
 * | `euler_angles` | `roll`, `pitch`, `yaw` | radians, about x, y and z, yaw first |
 * | `axis_angles` | `x`, `y`, `z`, `th` | an axis, and radians about it |
 * | `quaternion` | `w`, `x`, `y`, `z` | read without regard to case |
 *
 * Build mode keeps a frame's turn in the form its configuration already uses, so a
 * person who wrote Euler angles reads Euler angles back. Kept free of three.js so the
 * rules can be tested.
 */

import { aboutAxis, multiply, NO_TURN, type Rotation, rotate } from "./pose";

export type OrientationType =
  | "ov_degrees"
  | "ov_radians"
  | "euler_angles"
  | "axis_angles"
  | "quaternion";

/** A turn as a configuration writes it. */
export interface Orientation {
  type: OrientationType;
  value: Record<string, number>;
}

/** One number of an orientation's value, as a person types it. */
export interface OrientationField {
  key: string;
  /** What the field is called beside it. */
  label: string;
  unit: string;
}

const RADIANS = "rad";

/** Each form's numbers, in the order they are written and typed. */
export const ORIENTATION_FIELDS: Record<
  OrientationType,
  readonly OrientationField[]
> = {
  ov_degrees: [
    { key: "x", label: "o_x", unit: "" },
    { key: "y", label: "o_y", unit: "" },
    { key: "z", label: "o_z", unit: "" },
    { key: "th", label: "theta", unit: "°" },
  ],
  ov_radians: [
    { key: "x", label: "o_x", unit: "" },
    { key: "y", label: "o_y", unit: "" },
    { key: "z", label: "o_z", unit: "" },
    { key: "th", label: "theta", unit: RADIANS },
  ],
  euler_angles: [
    { key: "roll", label: "roll", unit: RADIANS },
    { key: "pitch", label: "pitch", unit: RADIANS },
    { key: "yaw", label: "yaw", unit: RADIANS },
  ],
  axis_angles: [
    { key: "x", label: "x", unit: "" },
    { key: "y", label: "y", unit: "" },
    { key: "z", label: "z", unit: "" },
    { key: "th", label: "theta", unit: RADIANS },
  ],
  quaternion: [
    { key: "w", label: "w", unit: "" },
    { key: "x", label: "x", unit: "" },
    { key: "y", label: "y", unit: "" },
    { key: "z", label: "z", unit: "" },
  ],
};

/** What each form is called, as a person reads it. */
export const ORIENTATION_NAMES: Record<OrientationType, string> = {
  ov_degrees: "Orientation vector, degrees",
  ov_radians: "Orientation vector, radians",
  euler_angles: "Euler angles",
  axis_angles: "Axis and angle",
  quaternion: "Quaternion",
};

/** Whether `type` is a form viam-server reads. */
export function isOrientationType(type: unknown): type is OrientationType {
  return typeof type === "string" && type in ORIENTATION_FIELDS;
}

/** The number written under `key`, or under it in any case for a quaternion, or 0. */
function read(value: Record<string, unknown>, key: string): number {
  const exact = value[key];
  if (typeof exact === "number") return exact;
  const other = Object.keys(value).find(
    (k) => k.toLowerCase() === key.toLowerCase(),
  );
  const found = other === undefined ? undefined : value[other];
  return typeof found === "number" ? found : 0;
}

const toDegrees = (radians: number) => (radians * 180) / Math.PI;
const toRadians = (degrees: number) => (degrees * Math.PI) / 180;

/**
 * The turn `orientation` describes, as viam-server reads it; none at all for no
 * orientation, or one of a form it does not read.
 */
export function rotationOf(
  orientation: { type?: unknown; value?: unknown } | null | undefined,
): Rotation {
  if (!orientation || !isOrientationType(orientation.type)) return NO_TURN;
  const value =
    typeof orientation.value === "object" && orientation.value !== null
      ? (orientation.value as Record<string, unknown>)
      : {};
  const n = (key: string) => read(value, key);
  switch (orientation.type) {
    case "ov_degrees":
      return fromVector(n("x"), n("y"), n("z"), toRadians(n("th")));
    case "ov_radians":
      return fromVector(n("x"), n("y"), n("z"), n("th"));
    case "euler_angles":
      // Yaw about z, then pitch about y, then roll about x, as RDK's
      // `EulerAngles.Quaternion`.
      return multiply(
        multiply(
          aboutAxis([0, 0, 1], toDegrees(n("yaw"))),
          aboutAxis([0, 1, 0], toDegrees(n("pitch"))),
        ),
        aboutAxis([1, 0, 0], toDegrees(n("roll"))),
      );
    case "axis_angles": {
      const axis = [n("x"), n("y"), n("z")] as const;
      // RDK turns an axis of no length into z.
      const along: readonly [number, number, number] =
        Math.hypot(...axis) === 0 ? [0, 0, 1] : axis;
      return aboutAxis(along, toDegrees(n("th")));
    }
    case "quaternion": {
      const q = { w: n("w"), x: n("x"), y: n("y"), z: n("z") };
      const length = Math.hypot(q.w, q.x, q.y, q.z);
      if (length === 0) return NO_TURN;
      return {
        w: q.w / length,
        x: q.x / length,
        y: q.y / length,
        z: q.z / length,
      };
    }
  }
}

/** How close to straight up or down viam-server counts a direction as at the pole. */
const POLE_RADIUS = 1e-4;

const aboutZ = (radians: number) => aboutAxis([0, 0, 1], toDegrees(radians));
const aboutY = (radians: number) => aboutAxis([0, 1, 0], toDegrees(radians));

/**
 * An orientation vector as RDK 1.16 reads one (`OrientationVector.Quaternion`):
 * about z by the direction's longitude, about y by its latitude, then about z by
 * `theta` radians, less the longitude within the pole radius, where theta is measured
 * as if the longitude were zero.
 */
function fromVector(x: number, y: number, z: number, theta: number): Rotation {
  const length = Math.hypot(x, y, z);
  const [ox, oy, oz] =
    length === 0 ? [0, 0, 1] : [x / length, y / length, z / length];
  const lat = Math.acos(Math.min(Math.max(oz, -1), 1));
  const lon = Math.atan2(oy, ox);
  const pole = 1 - Math.abs(oz) <= POLE_RADIUS;
  const twist = pole ? (oz > 0 ? theta - lon : theta + lon) : theta;
  return multiply(multiply(aboutZ(lon), aboutY(lat)), aboutZ(twist));
}

/**
 * `q` as the orientation vector RDK 1.16 reads back as `q`, theta in radians: the
 * direction z points, and the twist about it, plus the longitude within the pole
 * radius (see `fromVector`).
 */
function toVector(q: Rotation): {
  x: number;
  y: number;
  z: number;
  th: number;
} {
  const [ox, oy, oz] = rotate(q, [0, 0, 1]);
  const lat = Math.acos(Math.min(Math.max(oz, -1), 1));
  const lon = ox === 0 && oy === 0 ? 0 : Math.atan2(oy, ox);
  const base = multiply(aboutZ(lon), aboutY(lat));
  const rest = multiply({ w: base.w, x: -base.x, y: -base.y, z: -base.z }, q);
  let theta = 2 * Math.atan2(rest.z, rest.w);
  if (1 - Math.abs(oz) <= POLE_RADIUS) theta += oz > 0 ? lon : -lon;
  return {
    x: ox,
    y: oy,
    z: oz,
    th: Math.atan2(Math.sin(theta), Math.cos(theta)),
  };
}

/** `n` to `places` decimals, with no negative zero. */
export function tidy(n: number, places: number): number {
  const rounded = Number(n.toFixed(places));
  return rounded === 0 ? 0 : rounded;
}

/** Places kept for an angle in degrees, and for radians and unit numbers. */
const DEGREE_PLACES = 6;
const UNIT_PLACES = 9;

/**
 * `q` written as `type`, rounded to well under a micrometre or a millionth of a
 * degree. Written under the keys `previous` used when it was of the same form, so a
 * quaternion written `W` stays `W`.
 */
export function orientationAs(
  type: OrientationType,
  q: Rotation,
  previous?: Orientation | null,
): Orientation {
  const numbers = valuesOf(type, q);
  const keys =
    previous?.type === type
      ? Object.keys(previous.value)
      : ORIENTATION_FIELDS[type].map((f) => f.key);
  const value: Record<string, number> = {};
  for (const field of ORIENTATION_FIELDS[type]) {
    const key =
      keys.find((k) => k.toLowerCase() === field.key.toLowerCase()) ??
      field.key;
    value[key] = numbers[field.key];
  }
  return { type, value };
}

function valuesOf(type: OrientationType, q: Rotation): Record<string, number> {
  switch (type) {
    case "ov_degrees":
    case "ov_radians": {
      const ov = toVector(q);
      return {
        x: tidy(ov.x, UNIT_PLACES),
        y: tidy(ov.y, UNIT_PLACES),
        z: tidy(ov.z, UNIT_PLACES),
        th:
          type === "ov_degrees"
            ? tidy(toDegrees(ov.th), DEGREE_PLACES)
            : tidy(ov.th, UNIT_PLACES),
      };
    }
    case "euler_angles": {
      const { w, x, y, z } = q;
      const roll = Math.atan2(2 * (w * x + y * z), 1 - 2 * (x * x + y * y));
      const pitch = Math.asin(Math.min(Math.max(2 * (w * y - z * x), -1), 1));
      const yaw = Math.atan2(2 * (w * z + x * y), 1 - 2 * (y * y + z * z));
      return {
        roll: tidy(roll, UNIT_PLACES),
        pitch: tidy(pitch, UNIT_PLACES),
        yaw: tidy(yaw, UNIT_PLACES),
      };
    }
    case "axis_angles": {
      // The same turn with w at least zero, so the angle is at most a half turn.
      const s = q.w < 0 ? -1 : 1;
      const w = Math.min(1, s * q.w);
      const angle = 2 * Math.acos(w);
      const sin = Math.sqrt(Math.max(0, 1 - w * w));
      if (sin < 1e-12) return { x: 0, y: 0, z: 1, th: 0 };
      return {
        x: tidy((s * q.x) / sin, UNIT_PLACES),
        y: tidy((s * q.y) / sin, UNIT_PLACES),
        z: tidy((s * q.z) / sin, UNIT_PLACES),
        th: tidy(angle, UNIT_PLACES),
      };
    }
    case "quaternion":
      return {
        w: tidy(q.w, UNIT_PLACES),
        x: tidy(q.x, UNIT_PLACES),
        y: tidy(q.y, UNIT_PLACES),
        z: tidy(q.z, UNIT_PLACES),
      };
  }
}

/** How far apart two turns are, in degrees. */
export function turnBetween(a: Rotation, b: Rotation): number {
  // The turn from one to the other, measured by its sine as well as its cosine,
  // which keeps tiny angles exact where acos alone would not.
  const d = multiply({ w: a.w, x: -a.x, y: -a.y, z: -a.z }, b);
  return toDegrees(2 * Math.atan2(Math.hypot(d.x, d.y, d.z), Math.abs(d.w)));
}
