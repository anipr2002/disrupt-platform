/**
 * The Markdown an assistant writes, read into blocks to draw: paragraphs, headings,
 * lists, code, tables, quotes and rules, with code, bold, italics and links inside.
 * Only what assistants write is read, which keeps this small and lets it read words
 * still coming: an unclosed code fence is code to the end, and while `streaming`, an
 * unclosed `` ` `` or `**` in the last block takes the rest of it, so the marks never
 * flash on screen before their closing half arrives.
 *
 * Underscores mark italics only at the edges of words, so names like `motor_1` and
 * `joint_states` stay as written.
 */

export type Inline =
  | { kind: "text"; text: string }
  | { kind: "code"; text: string }
  | { kind: "strong"; children: Inline[] }
  | { kind: "em"; children: Inline[] }
  | { kind: "link"; children: Inline[]; href: string };

export type Align = "left" | "center" | "right" | null;

export type Block =
  | { kind: "paragraph"; inlines: Inline[] }
  | { kind: "heading"; level: number; inlines: Inline[] }
  | { kind: "list"; ordered: boolean; start: number; items: Block[][] }
  | { kind: "code"; lang: string; text: string; open: boolean }
  | {
      kind: "table";
      head: Inline[][];
      align: Align[];
      rows: Inline[][][];
    }
  | { kind: "quote"; blocks: Block[] }
  | { kind: "rule" };

const FENCE = /^ {0,3}(`{3,}|~{3,})\s*([^`\s]*)/;
const HEADING = /^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const RULE = /^ {0,3}([-*_])(?:\s*\1){2,}\s*$/;
const QUOTE = /^ {0,3}>\s?(.*)$/;
const ITEM = /^( *)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const TABLE_RULE = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;
/** A cell that holds a number, perhaps with a short unit: right-aligned. */
const NUMBER_CELL = /^[-+−]?(\d[\d,]*)?\.?\d+(e[-+]?\d+)?\s*[^\s\d]{0,6}$/i;

/** Reads `text` into blocks. */
export function parseMarkdown(text: string, streaming = false): Block[] {
  const blocks = readBlocks(text.replace(/\r\n?/g, "\n").split("\n"));
  if (streaming) closeLast(blocks);
  return blocks;
}

/** Lets the last block's unclosed marks take the rest of it. */
function closeLast(blocks: Block[]): void {
  const last = blocks.at(-1);
  if (!last) return;
  if (last.kind === "paragraph" || last.kind === "heading") {
    last.inlines = parseInline(inlineSource(last.inlines), true);
  } else if (last.kind === "list") {
    const item = last.items.at(-1);
    if (item) closeLast(item);
  } else if (last.kind === "quote") {
    closeLast(last.blocks);
  }
}

/** The source of a block's inlines, kept on the first text for closing later. */
const SOURCE = new WeakMap<Inline[], string>();

function inlineSource(inlines: Inline[]): string {
  return SOURCE.get(inlines) ?? "";
}

function inline(text: string): Inline[] {
  const inlines = parseInline(text, false);
  SOURCE.set(inlines, text);
  return inlines;
}

function startsBlock(line: string): boolean {
  return (
    FENCE.test(line) ||
    HEADING.test(line) ||
    RULE.test(line) ||
    QUOTE.test(line) ||
    ITEM.test(line)
  );
}

function cells(line: string): string[] {
  let row = line.trim();
  if (row.startsWith("|")) row = row.slice(1);
  if (row.endsWith("|") && !row.endsWith("\\|")) row = row.slice(0, -1);
  const out: string[] = [];
  let cell = "";
  let inCode = false;
  for (let i = 0; i < row.length; i++) {
    const ch = row[i];
    if (ch === "\\" && row[i + 1] === "|") {
      cell += "|";
      i++;
    } else if (ch === "`") {
      inCode = !inCode;
      cell += ch;
    } else if (ch === "|" && !inCode) {
      out.push(cell.trim());
      cell = "";
    } else {
      cell += ch;
    }
  }
  out.push(cell.trim());
  return out;
}

function readBlocks(lines: string[]): Block[] {
  const blocks: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i] ?? "";
    if (line.trim() === "") {
      i++;
      continue;
    }
    const fence = FENCE.exec(line);
    if (fence) {
      const mark = fence[1] ?? "```";
      const body: string[] = [];
      i++;
      let open = true;
      while (i < lines.length) {
        const next = lines[i] ?? "";
        const closing = next.trim();
        if (
          closing.length >= mark.length &&
          [...closing].every((c) => c === mark[0])
        ) {
          open = false;
          i++;
          break;
        }
        body.push(next);
        i++;
      }
      blocks.push({
        kind: "code",
        lang: fence[2] ?? "",
        text: body.join("\n"),
        open,
      });
      continue;
    }
    const heading = HEADING.exec(line);
    if (heading) {
      blocks.push({
        kind: "heading",
        level: heading[1]?.length ?? 1,
        inlines: inline(heading[2] ?? ""),
      });
      i++;
      continue;
    }
    if (RULE.test(line)) {
      blocks.push({ kind: "rule" });
      i++;
      continue;
    }
    if (QUOTE.test(line)) {
      const body: string[] = [];
      while (i < lines.length) {
        const quoted = QUOTE.exec(lines[i] ?? "");
        if (!quoted) break;
        body.push(quoted[1] ?? "");
        i++;
      }
      blocks.push({ kind: "quote", blocks: readBlocks(body) });
      continue;
    }
    if (line.includes("|") && TABLE_RULE.test(lines[i + 1] ?? "")) {
      const head = cells(line);
      const rule = cells(lines[i + 1] ?? "");
      const rows: string[][] = [];
      i += 2;
      while (i < lines.length) {
        const row = lines[i] ?? "";
        if (row.trim() === "" || !row.includes("|")) break;
        rows.push(cells(row));
        i++;
      }
      const align: Align[] = head.map((_, column) => {
        const mark = rule[column] ?? "";
        const left = mark.startsWith(":");
        const right = mark.endsWith(":");
        if (left && right) return "center";
        if (right) return "right";
        if (left) return "left";
        const body = rows.map((r) => r[column] ?? "").filter((c) => c !== "");
        return body.length > 0 && body.every((c) => NUMBER_CELL.test(c))
          ? "right"
          : null;
      });
      blocks.push({
        kind: "table",
        head: head.map(inline),
        align,
        rows: rows.map((row) => head.map((_, c) => inline(row[c] ?? ""))),
      });
      continue;
    }
    const item = ITEM.exec(line);
    if (item) {
      const read = readList(lines, i);
      blocks.push(read.list);
      i = read.next;
      continue;
    }
    const body: string[] = [line.trim()];
    i++;
    while (i < lines.length) {
      const next = lines[i] ?? "";
      if (next.trim() === "" || startsBlock(next)) break;
      if (next.includes("|") && TABLE_RULE.test(lines[i + 1] ?? "")) break;
      body.push(next.trim());
      i++;
    }
    blocks.push({ kind: "paragraph", inlines: inline(body.join(" ")) });
  }
  return blocks;
}

function readList(
  lines: string[],
  from: number,
): { list: Block & { kind: "list" }; next: number } {
  const first = ITEM.exec(lines[from] ?? "");
  const indent = first?.[1]?.length ?? 0;
  const marker = first?.[2] ?? "-";
  const ordered = /\d/.test(marker);
  const items: Block[][] = [];
  let i = from;
  while (i < lines.length) {
    const head = ITEM.exec(lines[i] ?? "");
    if (!head || (head[1]?.length ?? 0) !== indent) break;
    if (/\d/.test(head[2] ?? "") !== ordered) break;
    const content = indent + (head[2]?.length ?? 1) + 1;
    const body: string[] = [head[3] ?? ""];
    i++;
    while (i < lines.length) {
      const next = lines[i] ?? "";
      if (next.trim() === "") {
        // A blank line ends the item unless more of it, or the next item, follows.
        const after = lines[i + 1] ?? "";
        const following = ITEM.exec(after);
        const indented = after.length - after.trimStart().length;
        if (
          after.trim() !== "" &&
          (indented >= content ||
            (following && (following[1]?.length ?? 0) === indent))
        ) {
          if (indented >= content) body.push("");
          i++;
          continue;
        }
        break;
      }
      const indented = next.length - next.trimStart().length;
      const sibling = ITEM.exec(next);
      if (sibling && (sibling[1]?.length ?? 0) <= indent) break;
      if (indented >= content || (indented > indent && sibling)) {
        body.push(next.slice(Math.min(indented, content)));
      } else if (startsBlock(next)) {
        break;
      } else {
        body.push(next.trim());
      }
      i++;
    }
    items.push(readBlocks(body));
  }
  const start = ordered ? Number.parseInt(marker, 10) || 1 : 1;
  return { list: { kind: "list", ordered, start, items }, next: i };
}

/** Whether `text[at]` begins a word or ends one, for underscores. */
function isWordChar(ch: string | undefined): boolean {
  return ch !== undefined && /[\p{L}\p{N}]/u.test(ch);
}

/**
 * Reads the marks inside a block. With `closeOpen`, a mark with no closing half takes
 * the rest of the text, as it will once the rest arrives.
 */
export function parseInline(text: string, closeOpen = false): Inline[] {
  const out: Inline[] = [];
  let plain = "";
  const flush = () => {
    if (plain !== "") out.push({ kind: "text", text: plain });
    plain = "";
  };
  let i = 0;
  while (i < text.length) {
    const ch = text[i] ?? "";
    if (
      ch === "\\" &&
      i + 1 < text.length &&
      /[\\`*_[\]()#|>-]/.test(text[i + 1] ?? "")
    ) {
      plain += text[i + 1];
      i += 2;
      continue;
    }
    if (ch === "`") {
      let ticks = 1;
      while (text[i + ticks] === "`") ticks++;
      const fence = "`".repeat(ticks);
      const end = text.indexOf(fence, i + ticks);
      if (end >= 0 || closeOpen) {
        flush();
        const inner = text.slice(i + ticks, end >= 0 ? end : text.length);
        out.push({ kind: "code", text: ticks > 1 ? inner.trim() : inner });
        i = end >= 0 ? end + ticks : text.length;
        continue;
      }
      plain += fence;
      i += ticks;
      continue;
    }
    if ((ch === "*" || ch === "_") && text[i + 1] === ch) {
      const mark = ch + ch;
      const opens = ch === "*" || !isWordChar(text[i - 1]);
      const end = opens ? findClose(text, mark, i + 2) : -1;
      if (
        opens &&
        text[i + 2] !== " " &&
        (end >= 0 || (closeOpen && i + 2 < text.length))
      ) {
        flush();
        const inner = text.slice(i + 2, end >= 0 ? end : text.length);
        out.push({
          kind: "strong",
          children: parseInline(inner, closeOpen && end < 0),
        });
        i = end >= 0 ? end + 2 : text.length;
        continue;
      }
      plain += mark;
      i += 2;
      continue;
    }
    if (ch === "*" || ch === "_") {
      const opens =
        text[i + 1] !== undefined &&
        text[i + 1] !== " " &&
        (ch === "*" || !isWordChar(text[i - 1]));
      const end = opens ? findClose(text, ch, i + 1) : -1;
      if (end > i + 1) {
        flush();
        out.push({ kind: "em", children: parseInline(text.slice(i + 1, end)) });
        i = end + 1;
        continue;
      }
      plain += ch;
      i++;
      continue;
    }
    if (ch === "[") {
      const close = text.indexOf("]", i + 1);
      if (close > i && text[close + 1] === "(") {
        const end = text.indexOf(")", close + 2);
        if (end > close) {
          flush();
          out.push({
            kind: "link",
            children: parseInline(text.slice(i + 1, close)),
            href: text.slice(close + 2, end).trim(),
          });
          i = end + 1;
          continue;
        }
      }
    }
    plain += ch;
    i++;
  }
  flush();
  return out;
}

/** Where the closing `mark` is after `from`, by the rules of its kind; -1 if nowhere. */
function findClose(text: string, mark: string, from: number): number {
  let at = text.indexOf(mark, from);
  while (at >= 0) {
    const before = text[at - 1];
    const after = text[at + mark.length];
    const single = mark.length === 1;
    const doubled = single && (after === mark || before === mark);
    const underscoreOk = mark[0] !== "_" || !isWordChar(after);
    if (before !== " " && underscoreOk && !doubled) return at;
    at = text.indexOf(mark, at + mark.length);
  }
  return -1;
}

/** The words of some inlines, without their marks, as a person would copy them. */
export function plainText(inlines: Inline[]): string {
  return inlines
    .map((part) =>
      part.kind === "text" || part.kind === "code"
        ? part.text
        : plainText(part.children),
    )
    .join("");
}
