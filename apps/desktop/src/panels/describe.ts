/**
 * What a panel shows, in a few words for its title, and what it does with a topic or a
 * message path dropped on it: the small rules each panel's `describe` and `acceptDrop`
 * are made of (`registry.ts`). Free of React, so they can be tested.
 */

/** A topic, or a path into its messages, dragged onto a panel or the dashboard. */
export interface Dropped {
  /** The topic, such as `/odom`. */
  topic: string;
  /** Its schema's name, such as `nav_msgs/msg/Odometry`. */
  schema: string;
  /** A path into its messages, such as `/odom.pose.pose.position.x`; none for the whole. */
  path?: string;
  /** True when the path is known to reach a number, as a message tree knows its leaves. */
  numeric?: boolean;
}

/** A string setting, trimmed; null when it is empty or not a string. */
export function text(value: unknown): string | null {
  return typeof value === "string" && value.trim() !== "" ? value.trim() : null;
}

/** The first of `values` and how many more, as `"/a +2"`; null for none. */
export function firstAndMore(values: readonly string[]): string | null {
  const [first, ...rest] = values;
  if (!first) return null;
  return rest.length === 0 ? first : `${first} +${rest.length}`;
}

/** Schemas whose message is one number in a field named `data`, as `std_msgs` writes them. */
const ONE_NUMBER =
  /^(std_msgs|example_interfaces)\/(msg\/)?(Float(32|64)|U?Int(8|16|32|64)|Bool|Byte|Char)$/;

/**
 * The path a panel reading one number would take from what was dropped: the path given,
 * or the `data` of a message that holds only one number; null for a whole message of any
 * other kind, which reaches no single number.
 */
export function numberPath(dropped: Dropped): string | null {
  if (dropped.path) return dropped.numeric === false ? null : dropped.path;
  return ONE_NUMBER.test(dropped.schema) ? `${dropped.topic}.data` : null;
}

/** The path given, or the topic itself. */
export const pathOrTopic = (dropped: Dropped): string =>
  dropped.path ?? dropped.topic;

/** Whether `schema` is one of `schemas`, however the source writes its package. */
export function schemaIn(schema: string, schemas: readonly string[]): boolean {
  const bare = (name: string) =>
    name.replaceAll("::", "/").replace("/msg/", "/");
  const wanted = bare(schema);
  return schemas.some((s) => bare(s) === wanted);
}

/**
 * A drop that sets `key` to the topic dropped, when its schema is one of `schemas` (any,
 * when left out) and no path into it was dragged.
 */
export function setsTopic<Config extends object>(
  key: keyof Config & string,
  schemas?: readonly string[],
): (config: Config, dropped: Dropped) => Config | null {
  return (config, dropped) =>
    dropped.path || (schemas && !schemaIn(dropped.schema, schemas))
      ? null
      : { ...config, [key]: dropped.topic };
}
