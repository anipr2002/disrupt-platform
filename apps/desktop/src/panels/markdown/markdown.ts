/**
 * Markdown read into blocks a panel draws with React elements, never as HTML, so text
 * from a layout someone sent cannot put a script on the page.
 *
 * The part of CommonMark people write in a note beside their panels: headings, paragraphs,
 * lists (`-`, `*`, `+` and `1.`), fenced code, quotes and rules; and inside a line, `code`,
 * **strong**, *emphasis* and [links](https://…). A link goes only to `http`, `https` or
 * `mailto`; any other is shown as its text.
 */

/** A run of text inside a line. */
export type Inline =
  | { kind: "text"; text: string }
  | { kind: "code"; text: string }
  | { kind: "strong"; children: Inline[] }
  | { kind: "em"; children: Inline[] }
  | { kind: "link"; href: string; children: Inline[] };

export type Block =
  | { kind: "heading"; level: 1 | 2 | 3 | 4 | 5 | 6; children: Inline[] }
  | { kind: "paragraph"; children: Inline[] }
  | { kind: "list"; ordered: boolean; start: number; items: Inline[][] }
  | { kind: "code"; text: string }
  | { kind: "quote"; children: Inline[] }
  | { kind: "rule" };

const HEADING = /^(#{1,6})\s+(.*?)\s*#*\s*$/;
const BULLET = /^\s{0,3}[-*+]\s+(.*)$/;
const NUMBERED = /^\s{0,3}(\d{1,9})[.)]\s+(.*)$/;
const RULE = /^\s{0,3}([-*_])(\s*\1){2,}\s*$/;
const FENCE = /^\s{0,3}(```|~~~)/;
const QUOTE = /^\s{0,3}>\s?(.*)$/;

/** `text` read into blocks. */
export function readMarkdown(text: string): Block[] {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const blocks: Block[] = [];
  let paragraph: string[] = [];
  const endParagraph = () => {
    if (paragraph.length > 0)
      blocks.push({
        kind: "paragraph",
        children: readInline(paragraph.join(" ")),
      });
    paragraph = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const fence = FENCE.exec(line);
    if (fence) {
      endParagraph();
      const code: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trimStart().startsWith(fence[1])) {
        code.push(lines[i]);
        i++;
      }
      blocks.push({ kind: "code", text: code.join("\n") });
      continue;
    }
    if (line.trim() === "") {
      endParagraph();
      continue;
    }
    const heading = HEADING.exec(line);
    if (heading) {
      endParagraph();
      blocks.push({
        kind: "heading",
        level: heading[1].length as 1 | 2 | 3 | 4 | 5 | 6,
        children: readInline(heading[2]),
      });
      continue;
    }
    if (RULE.test(line)) {
      endParagraph();
      blocks.push({ kind: "rule" });
      continue;
    }
    const quote = QUOTE.exec(line);
    if (quote) {
      endParagraph();
      const said = [quote[1]];
      while (i + 1 < lines.length && QUOTE.test(lines[i + 1])) {
        i++;
        said.push(QUOTE.exec(lines[i])?.[1] ?? "");
      }
      blocks.push({ kind: "quote", children: readInline(said.join(" ")) });
      continue;
    }
    const bullet = BULLET.exec(line);
    const numbered = NUMBERED.exec(line);
    if (bullet || numbered) {
      endParagraph();
      const ordered = !bullet;
      const pattern = ordered ? NUMBERED : BULLET;
      const items: Inline[][] = [];
      const start = numbered ? Number(numbered[1]) : 1;
      let at = i;
      while (at < lines.length) {
        const item = pattern.exec(lines[at]);
        if (!item) break;
        items.push(readInline(ordered ? item[2] : item[1]));
        at++;
      }
      blocks.push({ kind: "list", ordered, start, items });
      i = at - 1;
      continue;
    }
    paragraph.push(line.trim());
  }
  endParagraph();
  return blocks;
}

/** Where a link may go: the web or an email. */
export function safeHref(href: string): string | null {
  const trimmed = href.trim();
  return /^(https?:\/\/|mailto:)/i.test(trimmed) ? trimmed : null;
}

/** A line's text read into runs. */
export function readInline(text: string): Inline[] {
  const runs: Inline[] = [];
  let plain = "";
  const flush = () => {
    if (plain) runs.push({ kind: "text", text: plain });
    plain = "";
  };
  let i = 0;
  while (i < text.length) {
    const rest = text.slice(i);
    if (
      rest[0] === "\\" &&
      rest.length > 1 &&
      /[\\`*_[\]()#>!-]/.test(rest[1])
    ) {
      plain += rest[1];
      i += 2;
      continue;
    }
    if (rest[0] === "`") {
      const end = rest.indexOf("`", 1);
      if (end > 0) {
        flush();
        runs.push({ kind: "code", text: rest.slice(1, end) });
        i += end + 1;
        continue;
      }
    }
    const strong = /^(\*\*|__)(?=\S)([\s\S]*?\S)\1/.exec(rest);
    if (strong) {
      flush();
      runs.push({ kind: "strong", children: readInline(strong[2]) });
      i += strong[0].length;
      continue;
    }
    const em = /^(\*|_)(?=\S)([\s\S]*?\S)\1(?!\1)/.exec(rest);
    if (em) {
      flush();
      runs.push({ kind: "em", children: readInline(em[2]) });
      i += em[0].length;
      continue;
    }
    const link = /^\[([^\]]*)\]\(([^)\s]*)\)/.exec(rest);
    if (link) {
      flush();
      const href = safeHref(link[2]);
      const children = readInline(link[1]);
      if (href) runs.push({ kind: "link", href, children });
      else runs.push(...children);
      i += link[0].length;
      continue;
    }
    plain += rest[0];
    i++;
  }
  flush();
  return runs;
}
