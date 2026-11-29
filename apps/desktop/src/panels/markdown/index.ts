import { ANY_SOURCE, definePanel } from "../registry";

/** Foxglove's settings for its Markdown panel. */
export interface MarkdownConfig {
  /** The text, in Markdown. */
  markdown: string;
  /** Its size in pixels; the app's when left out. */
  fontSize?: number;
}

/** Fixed text beside the data: what to look for, how to read a plot, who to ask. */
export default definePanel<MarkdownConfig>({
  type: "Markdown",
  title: "Markdown",
  words: "Notes in Markdown, beside the data",
  sources: ANY_SOURCE,
  defaultConfig: { markdown: "" },
  settings: () => [
    {
      input: "text",
      key: "markdown",
      label: "Text",
      multiline: true,
      placeholder: "# Notes",
    },
    {
      input: "number",
      key: "fontSize",
      label: "Font size",
      unit: "px",
      min: 8,
      max: 48,
      step: 1,
      placeholder: "13",
    },
  ],
  load: () => import("./markdown-panel"),
});
