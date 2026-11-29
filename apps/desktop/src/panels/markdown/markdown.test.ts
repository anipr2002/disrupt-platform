import { describe, expect, it } from "vitest";
import { checkDefinition } from "../check-definition";
import markdown from ".";
import { readInline, readMarkdown, safeHref } from "./markdown";

describe("the Markdown panel's definition", () => {
  it("should be sound, under Foxglove's type and setting name", () => {
    checkDefinition(markdown);
    expect(markdown.type).toBe("Markdown");
    expect(markdown.defaultConfig).toEqual({ markdown: "" });
  });
});

describe("readMarkdown", () => {
  it("should read headings, paragraphs joined across lines, and rules", () => {
    expect(readMarkdown("# Arm\n\nfirst\nsecond\n\n---")).toEqual([
      { kind: "heading", level: 1, children: [{ kind: "text", text: "Arm" }] },
      { kind: "paragraph", children: [{ kind: "text", text: "first second" }] },
      { kind: "rule" },
    ]);
  });

  it("should read bullet and numbered lists, numbered from where they start", () => {
    expect(readMarkdown("- a\n* b\n\n3. c\n4. d")).toEqual([
      {
        kind: "list",
        ordered: false,
        start: 1,
        items: [[{ kind: "text", text: "a" }], [{ kind: "text", text: "b" }]],
      },
      {
        kind: "list",
        ordered: true,
        start: 3,
        items: [[{ kind: "text", text: "c" }], [{ kind: "text", text: "d" }]],
      },
    ]);
  });

  it("should keep fenced code as written, with no inline reading", () => {
    expect(
      readMarkdown("```\nros2 topic echo /odom\n**not bold**\n```"),
    ).toEqual([{ kind: "code", text: "ros2 topic echo /odom\n**not bold**" }]);
  });

  it("should read a quote over several lines as one", () => {
    expect(readMarkdown("> stop\n> first")).toEqual([
      { kind: "quote", children: [{ kind: "text", text: "stop first" }] },
    ]);
  });

  it("should read nothing from blank text", () => {
    expect(readMarkdown(" \n\n")).toEqual([]);
  });
});

describe("readInline", () => {
  it("should read code, strong, emphasis and links", () => {
    expect(readInline("`a` **b** *c* [d](https://e.dev)")).toEqual([
      { kind: "code", text: "a" },
      { kind: "text", text: " " },
      { kind: "strong", children: [{ kind: "text", text: "b" }] },
      { kind: "text", text: " " },
      { kind: "em", children: [{ kind: "text", text: "c" }] },
      { kind: "text", text: " " },
      {
        kind: "link",
        href: "https://e.dev",
        children: [{ kind: "text", text: "d" }],
      },
    ]);
  });

  it("should show a link that goes anywhere but the web or an email as its text", () => {
    expect(readInline("[run](javascript:alert(1))")).toEqual([
      { kind: "text", text: "run" },
      { kind: "text", text: ")" },
    ]);
  });

  it("should read an escaped mark as itself", () => {
    expect(readInline("\\*not em\\*")).toEqual([
      { kind: "text", text: "*not em*" },
    ]);
  });
});

describe("safeHref", () => {
  it("should let only http, https and mailto through", () => {
    expect(safeHref(" https://foxglove.dev ")).toBe("https://foxglove.dev");
    expect(safeHref("mailto:a@b.c")).toBe("mailto:a@b.c");
    expect(safeHref("javascript:alert(1)")).toBeNull();
    expect(safeHref("file:///etc/passwd")).toBeNull();
  });
});
