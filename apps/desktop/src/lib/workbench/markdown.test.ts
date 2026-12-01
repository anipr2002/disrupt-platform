import { describe, expect, it } from "vitest";
import { type Block, parseInline, parseMarkdown, plainText } from "./markdown";

const text = (t: string) => ({ kind: "text", text: t });

describe("parseMarkdown", () => {
  it("joins the lines of a paragraph and parts paragraphs at blank lines", () => {
    expect(parseMarkdown("One\ntwo.\n\nThree.")).toEqual([
      { kind: "paragraph", inlines: [text("One two.")] },
      { kind: "paragraph", inlines: [text("Three.")] },
    ]);
  });

  it("reads headings, rules and quotes", () => {
    const blocks = parseMarkdown("## Motors\n---\n> held at 0.5 A");
    expect(blocks.map((b) => b.kind)).toEqual(["heading", "rule", "quote"]);
    expect(blocks[0]).toMatchObject({ level: 2, inlines: [text("Motors")] });
    expect(blocks[2]).toMatchObject({
      blocks: [{ kind: "paragraph", inlines: [text("held at 0.5 A")] }],
    });
  });

  it("reads a fenced block as code, untouched", () => {
    expect(parseMarkdown("```rust\nlet x = **y**;\n```\nAfter")).toEqual([
      { kind: "code", lang: "rust", text: "let x = **y**;", open: false },
      { kind: "paragraph", inlines: [text("After")] },
    ]);
  });

  it("reads an unclosed fence as code to the end, still open", () => {
    expect(parseMarkdown("```\nline 1\nline 2")).toEqual([
      { kind: "code", lang: "", text: "line 1\nline 2", open: true },
    ]);
  });

  it("reads bulleted and numbered lists, and a list inside an item", () => {
    const [list] = parseMarkdown("3. first\n   - inner\n4. second") as [
      Block & { kind: "list" },
    ];
    expect(list).toMatchObject({ kind: "list", ordered: true, start: 3 });
    expect(list.items).toHaveLength(2);
    expect(list.items[0]?.[1]).toMatchObject({ kind: "list", ordered: false });
    expect(list.items[1]).toEqual([
      { kind: "paragraph", inlines: [text("second")] },
    ]);
  });

  it("keeps a list going across a blank line before its next item", () => {
    const [list] = parseMarkdown("- a\n\n- b") as [Block & { kind: "list" }];
    expect(list.items).toHaveLength(2);
  });

  it("ends a list at the paragraph after a blank line", () => {
    const blocks = parseMarkdown("- a\n\nAfter.");
    expect(blocks.map((b) => b.kind)).toEqual(["list", "paragraph"]);
  });

  it("reads a table, right-aligning a column of numbers", () => {
    const [table] = parseMarkdown(
      "| Joint | Position |\n|---|---|\n| `j0` | 0.52 rad |\n| `j1` | -1.3 rad |",
    ) as [Block & { kind: "table" }];
    expect(table.kind).toBe("table");
    expect(table.align).toEqual([null, "right"]);
    expect(table.head).toEqual([[text("Joint")], [text("Position")]]);
    expect(table.rows[1]).toEqual([
      [{ kind: "code", text: "j1" }],
      [text("-1.3 rad")],
    ]);
  });

  it("takes the alignment a table's rule gives", () => {
    const [table] = parseMarkdown("a|b|c\n:-|:-:|-:\n1|2|3") as [
      Block & { kind: "table" },
    ];
    expect(table.align).toEqual(["left", "center", "right"]);
  });

  it("reads a table's header as a paragraph until its rule arrives", () => {
    expect(parseMarkdown("| a | b |", true)[0]?.kind).toBe("paragraph");
  });

  it("keeps a pipe inside code within its cell", () => {
    const [table] = parseMarkdown("a|b\n-|-\n`x|y`|2") as [
      Block & { kind: "table" },
    ];
    expect(table.rows[0]?.[0]).toEqual([{ kind: "code", text: "x|y" }]);
  });

  it("closes an unfinished mark at the end while words still come", () => {
    expect(parseMarkdown("The arm is **stal", true)).toEqual([
      {
        kind: "paragraph",
        inlines: [
          text("The arm is "),
          { kind: "strong", children: [text("stal")] },
        ],
      },
    ]);
    expect(parseMarkdown("Read `motor", true)[0]).toMatchObject({
      inlines: [text("Read "), { kind: "code", text: "motor" }],
    });
  });

  it("shows an unfinished mark as written once the words have all come", () => {
    expect(parseMarkdown("2 ** 3")[0]).toMatchObject({
      inlines: [text("2 ** 3")],
    });
  });

  it("closes only the last block's marks", () => {
    const blocks = parseMarkdown("a `b\n\nc **d", true);
    expect(blocks[0]).toMatchObject({ inlines: [text("a `b")] });
    expect(blocks[1]).toMatchObject({
      inlines: [text("c "), { kind: "strong", children: [text("d")] }],
    });
  });

  it("closes the marks of the last item of a list", () => {
    const [list] = parseMarkdown("- one\n- **two", true) as [
      Block & { kind: "list" },
    ];
    expect(list.items[1]?.[0]).toMatchObject({
      inlines: [{ kind: "strong", children: [text("two")] }],
    });
  });
});

describe("parseInline", () => {
  it("reads code, bold, italics and links", () => {
    expect(
      parseInline("Use `read` for **all** *six* [docs](https://x.dev)."),
    ).toEqual([
      text("Use "),
      { kind: "code", text: "read" },
      text(" for "),
      { kind: "strong", children: [text("all")] },
      text(" "),
      { kind: "em", children: [text("six")] },
      text(" "),
      { kind: "link", children: [text("docs")], href: "https://x.dev" },
      text("."),
    ]);
  });

  it("leaves underscores inside names alone", () => {
    expect(parseInline("motor_1 and joint_states_2")).toEqual([
      text("motor_1 and joint_states_2"),
    ]);
    expect(parseInline("an _aside_ here")).toEqual([
      text("an "),
      { kind: "em", children: [text("aside")] },
      text(" here"),
    ]);
  });

  it("leaves a lone star, as in arithmetic, as written", () => {
    expect(parseInline("2 * 3 * 4")).toEqual([text("2 * 3 * 4")]);
  });

  it("keeps marks inside code as written", () => {
    expect(parseInline("`**x**`")).toEqual([{ kind: "code", text: "**x**" }]);
  });

  it("takes an escaped mark as the character", () => {
    expect(parseInline("\\*not\\*")).toEqual([text("*not*")]);
  });
});

describe("plainText", () => {
  it("gives the words without their marks", () => {
    expect(plainText(parseInline("**Stop** `motor1` now"))).toBe(
      "Stop motor1 now",
    );
  });
});
