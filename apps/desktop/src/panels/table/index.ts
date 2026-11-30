import { tableHooks } from "../hooks";
import { ANY_SOURCE, definePanel } from "../registry";
import type { TableConfig } from "./shape";

export type { TableConfig } from "./shape";

/** The latest message, or a path into it, as a table. */
export default definePanel<TableConfig>({
  type: "Table",
  title: "Table",
  words: "The latest message, or a list in it, as rows and columns",
  sources: ANY_SOURCE.filter((kind) => kind !== "machine"),
  defaultConfig: { topicPath: "" },
  settings: () => [
    {
      input: "text",
      key: "topicPath",
      label: "Message path",
      placeholder: "/diagnostics.status",
      help: "A topic shows its whole message; a path into it, that part.",
    },
  ],
  ...tableHooks,
  load: () => import("./table-panel"),
});
