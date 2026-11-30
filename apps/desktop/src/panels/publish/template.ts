/**
 * A message with every field at its zero value, made from a topic's definition, as
 * Foxglove's Publish panel fills its editor on choosing a topic. The definition is read
 * through the Plot processor's path check (`{"check": "/topic."}`), which lists the
 * fields after a path with their types, so no new request is needed: one question per
 * message type nested in it.
 */

/** One field the path check suggests: its name and its type, as `float64[3]`. */
export interface FieldSuggestion {
  text: string;
  detail: string;
}

/** Asks for the fields after `path` (which ends in a dot). */
export type FieldsOf = (path: string) => Promise<FieldSuggestion[]>;

/** How deep a template goes: a message nested deeper is left as `{}`. */
const MOST_DEPTH = 8;
/** The most questions one template asks, so a huge definition cannot stall the panel. */
const MOST_QUESTIONS = 64;

const NUMBERS = new Set([
  "int8",
  "uint8",
  "int16",
  "uint16",
  "int32",
  "uint32",
  "int64",
  "uint64",
  "float32",
  "float64",
  "byte",
  "char",
]);

/** The zero of a primitive type, or undefined for a message type. */
function primitiveZero(type: string): unknown {
  if (NUMBERS.has(type)) return 0;
  if (type === "bool") return false;
  if (type === "string" || type === "wstring") return "";
  if (type === "time" || type === "duration") return { sec: 0, nsec: 0 };
  return undefined;
}

/** `float64[3]` → element `float64`, length 3; `uint8[]` → length null; else no array. */
function arrayOf(
  type: string,
): { element: string; length: number | null } | null {
  const match = /^(.*)\[(\d*)\]$/.exec(type);
  if (!match) return null;
  return {
    element: match[1],
    length: match[2] === "" ? null : Number(match[2]),
  };
}

/** Field names that need quoting in a path are quoted there; JSON wants them bare. */
function bare(name: string): string {
  if (name.startsWith('"') && name.endsWith('"')) {
    try {
      return JSON.parse(name) as string;
    } catch {
      return name;
    }
  }
  return name;
}

/**
 * The message on `topic` with every field at its zero: numbers 0, booleans false,
 * strings empty, variable arrays empty, fixed arrays filled. Null when the source has no
 * definition for the topic (it does not offer it, or its schema has none).
 */
export async function templateOf(
  topic: string,
  fieldsOf: FieldsOf,
): Promise<Record<string, unknown> | null> {
  let asked = 0;
  const walk = async (
    path: string,
    depth: number,
  ): Promise<Record<string, unknown> | null> => {
    if (asked >= MOST_QUESTIONS || depth > MOST_DEPTH) return {};
    asked += 1;
    const fields = await fieldsOf(`${path}.`);
    if (fields.length === 0) return depth === 0 ? null : {};
    const out: Record<string, unknown> = {};
    for (const field of fields) {
      const name = bare(field.text);
      const array = arrayOf(field.detail);
      if (array) {
        if (array.length === null) {
          out[name] = [];
          continue;
        }
        const zero = primitiveZero(array.element);
        if (zero !== undefined) {
          out[name] = Array.from({ length: array.length }, () =>
            structuredClone(zero),
          );
        } else {
          const element = await walk(`${path}.${field.text}[0]`, depth + 1);
          out[name] = Array.from({ length: array.length }, () =>
            structuredClone(element ?? {}),
          );
        }
        continue;
      }
      const zero = primitiveZero(field.detail);
      out[name] =
        zero !== undefined
          ? zero
          : ((await walk(`${path}.${field.text}`, depth + 1)) ?? {});
    }
    // A quaternion of zeros turns nothing into nothing; its identity is what a person
    // means by "no turn", as ROS 2's own default for `w` is.
    const keys = Object.keys(out);
    if (keys.join() === "x,y,z,w" && keys.every((k) => out[k] === 0)) out.w = 1;
    return out;
  };
  return walk(topic, 0);
}

/**
 * Requests of service types that are called by hand most, by the type's name with or
 * without `/srv/`: the source says only a service's type, not its definition, so these
 * are the templates Service Call can offer.
 */
const SERVICE_REQUESTS: Record<string, unknown> = {
  "std_srvs/Empty": {},
  "std_srvs/Trigger": {},
  "std_srvs/SetBool": { data: false },
  "rcl_interfaces/GetParameters": { names: [] },
  "rcl_interfaces/ListParameters": { prefixes: [], depth: 0 },
  "rcl_interfaces/DescribeParameters": { names: [] },
  "rcl_interfaces/GetParameterTypes": { names: [] },
  "rcl_interfaces/SetParameters": {
    parameters: [
      {
        name: "",
        value: {
          type: 0,
          bool_value: false,
          integer_value: 0,
          double_value: 0,
          string_value: "",
          byte_array_value: [],
          bool_array_value: [],
          integer_array_value: [],
          double_array_value: [],
          string_array_value: [],
        },
      },
    ],
  },
  "type_description_interfaces/GetTypeDescription": {
    type_name: "",
    type_hash: "",
    include_type_sources: true,
  },
  "lifecycle_msgs/GetState": {},
  "lifecycle_msgs/ChangeState": { transition: { id: 0, label: "" } },
  "nav_msgs/GetMap": {},
};

/** The request template of a common service type; null for one not known. */
export function serviceRequestOf(type: string | undefined): unknown | null {
  if (!type) return null;
  const key = type.replace("/srv/", "/");
  return key in SERVICE_REQUESTS
    ? structuredClone(SERVICE_REQUESTS[key])
    : null;
}
