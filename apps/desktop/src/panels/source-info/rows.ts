/**
 * What a Data Source Info panel lists: the source's topics by name, each with its
 * schema and how its messages are written, and how many there are of each schema.
 */

import type { Topic } from "../context";

/** One row: a topic, its schema, and how its messages and schema are written. */
export interface Row {
  topic: string;
  schema: string;
  /** Such as `cdr · ros2msg`; empty when the source does not say. */
  encoding: string;
}

/** The topics as rows, by name; a topic listed twice is listed once. */
export function rowsOf(topics: readonly Topic[]): Row[] {
  const seen = new Set<string>();
  return [...topics]
    .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))
    .filter((topic) => {
      if (seen.has(topic.name)) return false;
      seen.add(topic.name);
      return true;
    })
    .map((topic) => ({
      topic: topic.name,
      schema: topic.schemaName,
      encoding: [topic.encoding, topic.schemaEncoding]
        .filter((part) => part.trim() !== "")
        .join(" · "),
    }));
}

/** What the panel says of how many topics and schemas there are. */
export function countWords(rows: readonly Row[]): string {
  const schemas = new Set(rows.map((row) => row.schema)).size;
  const topics = rows.length === 1 ? "1 topic" : `${rows.length} topics`;
  const kinds = schemas === 1 ? "1 schema" : `${schemas} schemas`;
  return `${topics}, ${kinds}`;
}
