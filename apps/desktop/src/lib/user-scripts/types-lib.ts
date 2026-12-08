/**
 * The TypeScript a user script is checked against besides JavaScript itself, as
 * Foxglove gives it: `./types`, with `Input<"/topic">` and `Message<"pkg/Type">`, and
 * behind it `generatedTypes.ts`, one type for every schema the source's topics use and
 * every topic by name, made from the source's own definitions
 * (`disrupt_live::processor::scripts`, asked `{"types":true}`).
 */

/** A field as Foxglove's `RosDatatypes` describes it. */
export interface DatatypeField {
  name: string;
  type: string;
  isArray: boolean;
  isComplex: boolean;
  arrayLength?: number;
}

/** What the source says of its types. */
export interface SourceTypes {
  topics: readonly { name: string; schemaName: string }[];
  datatypes: Readonly<
    Record<string, { definitions: readonly DatatypeField[] }>
  >;
}

/** ROS primitives as TypeScript writes them, as in Foxglove's generated types. */
const PRIMITIVES: Readonly<Record<string, string>> = {
  bool: "boolean",
  int8: "number",
  uint8: "number",
  int16: "number",
  uint16: "number",
  int32: "number",
  uint32: "number",
  float32: "number",
  float64: "number",
  int64: "bigint",
  uint64: "bigint",
  string: "string",
  wstring: "string",
  time: "Time",
  duration: "Duration",
};

/** Arrays of these primitives reach a script as typed arrays. */
const TYPED_ARRAYS: Readonly<Record<string, string>> = {
  uint8: "Uint8Array",
  int8: "Int8Array",
  int16: "Int16Array",
  uint16: "Uint16Array",
  int32: "Int32Array",
  uint32: "Uint32Array",
  int64: "BigInt64Array",
  uint64: "BigUint64Array",
  float32: "Float32Array",
  float64: "Float64Array",
};

const quoted = (text: string) => JSON.stringify(text);

/**
 * The type of a field. Byte arrays are `Uint8Array`, as the data link sends them; other
 * arrays of numbers stay arrays, as they arrive decoded.
 */
function fieldType(field: DatatypeField): string {
  if (field.isArray && field.type === "uint8") return TYPED_ARRAYS.uint8;
  const one =
    PRIMITIVES[field.type] ?? `MessageTypeBySchemaName[${quoted(field.type)}]`;
  return field.isArray ? `${one}[]` : one;
}

/** `generatedTypes.ts` for the source's topics and types. */
export function generateTypesLib(types: SourceTypes): string {
  const datatypes = new Map(Object.entries(types.datatypes));
  // A topic's schema the source did not describe is an empty type, so scripts still
  // compile, as Foxglove does.
  for (const topic of types.topics) {
    if (!datatypes.has(topic.schemaName)) {
      datatypes.set(topic.schemaName, { definitions: [] });
    }
  }
  const bySchema = [...datatypes]
    .map(([name, { definitions }]) => {
      const fields = definitions
        .map((field) => `    ${quoted(field.name)}: ${fieldType(field)};`)
        .join("\n");
      return `  ${quoted(name)}: {\n${fields}\n  };`;
    })
    .join("\n");
  const byTopic = types.topics
    .map(
      (topic) =>
        `  ${quoted(topic.name)}: MessageTypeBySchemaName[${quoted(topic.schemaName)}];`,
    )
    .join("\n");
  return `type Time = { sec: number; nsec: number };
type Duration = Time;

/**
 * Every schema of the data source by name. You probably want Message<...> instead.
 */
export type MessageTypeBySchemaName = {
${bySchema}
};

/**
 * Every topic of the data source by name. You probably want Input<"/topic"> instead.
 */
export type MessageTypeByTopic = {
${byTopic}
};
`;
}

/** The `./types` module scripts import, as Foxglove's. */
export const TYPES_MODULE = `import { MessageTypeByTopic, MessageTypeBySchemaName } from "./generatedTypes";

/**
 * The type of a message of a schema, such as Message<"geometry_msgs/Pose">. A schema the
 * data source does not have is any.
 */
export type Message<T extends string> = T extends keyof MessageTypeBySchemaName
  ? MessageTypeBySchemaName[T]
  : any;

/**
 * The event a script is given for a message of an input topic, such as
 * Input<"/points">. For several inputs, a union: Input<"/a"> | Input<"/b">.
 */
export type Input<T extends keyof MessageTypeByTopic> = {
  topic: T;
  receiveTime: Time;
  message: MessageTypeByTopic[T];
};

export type Time = { sec: number; nsec: number };
export type Duration = Time;
export type RGBA = { r: number; g: number; b: number; a: number };
export type Point = { x: number; y: number; z: number };
export type Vector3 = Point;
export type Quaternion = { x: number; y: number; z: number; w: number };
export type Pose = { position: Point; orientation: Quaternion };
export type Header = { frame_id: string; stamp: Time; seq?: number };
export type Translation = Point;
export type Rotation = Quaternion;
export type Transform = {
  header: Header;
  child_frame_id: string;
  transform: { translation: Translation; rotation: Rotation };
};
`;
