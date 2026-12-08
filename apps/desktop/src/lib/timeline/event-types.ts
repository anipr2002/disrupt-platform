/**
 * Event types, as Foxglove's are: a name, a colour and an ordered list of typed
 * properties, some required. Kept on this computer by the engine
 * (`disrupt_live::event_types`) for every recording. An event is of a type when its
 * `type` property names one; its properties are kept as text, a yes or no as `true` or
 * `false` and a choice of several as a JSON list.
 *
 * What a person types is checked here as they type it, property by property, as
 * Foxglove's editor does inline; the engine checks again when it keeps it, in the same
 * words. No page here.
 */

import { SERIES_COLORS } from "../workbench/palette";

/** A kind of value, as Foxglove's event types offer them. */
export type PropertyKind =
  | "text"
  | "multiline_text"
  | "boolean"
  | "number"
  | "select"
  | "multi_select";

/** Each kind, in the order a menu offers them, with its words. */
export const KINDS: readonly { kind: PropertyKind; label: string }[] = [
  { kind: "text", label: "Text" },
  { kind: "multiline_text", label: "Text over lines" },
  { kind: "number", label: "Number" },
  { kind: "boolean", label: "Yes or no" },
  { kind: "select", label: "One of" },
  { kind: "multi_select", label: "Any of" },
];

/** One property a type gives its events. */
export interface PropertyDef {
  key: string;
  kind: PropertyKind;
  required: boolean;
  /** What can be chosen, for a choice. */
  options: string[];
}

/** A kind of event. */
export interface EventType {
  name: string;
  /** A slot of the series colours. */
  color: number;
  properties: PropertyDef[];
}

/** The property that names an event's type. */
export const TYPE_KEY = "type";

/** Types as the engine sends them. */
export function readTypes(wire: unknown): EventType[] {
  const types = (wire as { types?: unknown[] }).types ?? [];
  return types.map((t) => {
    const w = t as Partial<EventType> & { properties?: Partial<PropertyDef>[] };
    return {
      name: w.name ?? "",
      color: w.color ?? 0,
      properties: (w.properties ?? []).map((p) => ({
        key: p.key ?? "",
        kind: p.kind ?? "text",
        required: p.required ?? false,
        options: p.options ?? [],
      })),
    };
  });
}

/** A type's colour. */
export function typeColor(type: EventType): string {
  return SERIES_COLORS[type.color % SERIES_COLORS.length];
}

/** The type `metadata` names, among `types`. */
export function typeOf(
  types: readonly EventType[],
  metadata: Readonly<Record<string, string>>,
): EventType | null {
  const name = metadata[TYPE_KEY]?.trim();
  if (!name) return null;
  return types.find((t) => t.name === name) ?? null;
}

/** Whether a property is a choice, and so has options. */
export function isChoice(kind: PropertyKind): boolean {
  return kind === "select" || kind === "multi_select";
}

/** The options chosen of several, from the JSON list they are kept as; none if unreadable. */
export function chosenOf(value: string | undefined): string[] {
  if (!value?.trim()) return [];
  try {
    const list: unknown = JSON.parse(value);
    return Array.isArray(list)
      ? list.filter((v): v is string => typeof v === "string")
      : [];
  } catch {
    return [];
  }
}

/** Options chosen of several, as they are kept: a JSON list, or nothing for none. */
export function chosenText(options: readonly string[]): string {
  return options.length === 0 ? "" : JSON.stringify(options);
}

/**
 * What is wrong with each property `values` gives for `type`, by key, in the engine's
 * words: a required one left empty, a number that is not one, a choice not offered.
 */
export function problemsOf(
  type: EventType,
  values: Readonly<Record<string, string>>,
): Record<string, string> {
  const problems: Record<string, string> = {};
  for (const property of type.properties) {
    const { key } = property;
    const value = values[key]?.trim() ?? "";
    if (!value) {
      if (property.required)
        problems[key] = `\`${key}\` is required by the type \`${type.name}\``;
      continue;
    }
    switch (property.kind) {
      case "number":
        if (value === "" || !Number.isFinite(Number(value)))
          problems[key] = `\`${key}\` must be a number`;
        break;
      case "boolean":
        if (value !== "true" && value !== "false")
          problems[key] = `\`${key}\` must be true or false`;
        break;
      case "select":
        if (!property.options.includes(value))
          problems[key] =
            `\`${key}\` must be one of ${property.options.join(", ")}`;
        break;
      case "multi_select": {
        const other = chosenOf(value).find(
          (c) => !property.options.includes(c),
        );
        if (other !== undefined)
          problems[key] =
            `\`${key}\` offers no \`${other}\`: it offers ${property.options.join(", ")}`;
        break;
      }
      default:
        break;
    }
  }
  return problems;
}

/**
 * An event's properties once its type is `type` (or none): its `type` set or taken
 * away, and every other property kept, so changing the type loses nothing typed.
 */
export function withType(
  metadata: Readonly<Record<string, string>>,
  type: EventType | null,
): Record<string, string> {
  const next = { ...metadata };
  if (type) next[TYPE_KEY] = type.name;
  else delete next[TYPE_KEY];
  return next;
}

/**
 * Why a type as typed cannot be kept, as the engine would say, or null: no name, a
 * name another type has, a property with no name or given twice, or a choice with no
 * options.
 */
export function typeProblem(
  type: EventType,
  others: readonly EventType[],
): string | null {
  const name = type.name.trim();
  if (!name) return "a type needs a name";
  if (others.some((t) => t.name === name))
    return `there is already a type named \`${name}\``;
  const keys = new Set<string>();
  for (const property of type.properties) {
    const key = property.key.trim();
    if (!key) return "each property needs a name";
    if (key === TYPE_KEY)
      return `\`${TYPE_KEY}\` names the event's type, not a property`;
    if (keys.has(key)) return `\`${key}\` is given twice`;
    keys.add(key);
    if (isChoice(property.kind)) {
      const options = property.options.map((o) => o.trim()).filter(Boolean);
      if (options.length === 0)
        return `\`${key}\` is a choice, so it needs options`;
      const seen = new Set<string>();
      for (const option of options) {
        if (seen.has(option)) return `\`${key}\` offers \`${option}\` twice`;
        seen.add(option);
      }
    }
  }
  return null;
}

/** Options typed one to a line or between commas, as a choice keeps them. */
export function optionsOf(text: string): string[] {
  return text
    .split(/[\n,]/)
    .map((o) => o.trim())
    .filter(Boolean);
}
