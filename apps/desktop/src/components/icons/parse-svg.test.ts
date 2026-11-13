import { describe, expect, it } from "vitest";
import { componentName, parseIconSvg } from "./parse-svg";

const svg = (body: string) =>
  `<svg width="24" height="24" viewBox="0 0 24 24" fill="none" xmlns="http://www.w3.org/2000/svg">\n${body}\n</svg>`;

describe("parseIconSvg", () => {
  it("reads a path and its shape", () => {
    expect(parseIconSvg(svg('<path d="M1 2H3Z" fill="#13193A"/>'))).toEqual([
      { kind: "path", d: "M1 2H3Z", opacity: 1, evenOdd: false },
    ]);
  });

  it("keeps a path's lighter tone", () => {
    const [shape] = parseIconSvg(
      svg('<path opacity="0.4" d="M1 2Z" fill="#13193A"/>'),
    );

    expect(shape).toMatchObject({ opacity: 0.4 });
  });

  it("notes a path that is filled by the even-odd rule", () => {
    const [shape] = parseIconSvg(
      svg(
        '<path d="M1 2Z" fill-rule="evenodd" clip-rule="evenodd" fill="#13193A"/>',
      ),
    );

    expect(shape).toMatchObject({ evenOdd: true });
  });

  it("keeps a group together, so its paths share one tone where they overlap", () => {
    const shapes = parseIconSvg(
      svg(
        '<g opacity="0.4">\n<path d="M1Z" fill="#13193A"/>\n<path d="M2Z" fill="#13193A"/>\n</g>',
      ),
    );

    expect(shapes).toEqual([
      {
        kind: "group",
        opacity: 0.4,
        children: [
          { kind: "path", d: "M1Z", opacity: 1, evenOdd: false },
          { kind: "path", d: "M2Z", opacity: 1, evenOdd: false },
        ],
      },
    ]);
  });

  it("keeps shapes in the order they are drawn", () => {
    const shapes = parseIconSvg(
      svg('<path d="M1Z" fill="#13193A"/>\n<path d="M2Z" fill="#13193A"/>'),
    );

    expect(shapes.map((shape) => shape.kind === "path" && shape.d)).toEqual([
      "M1Z",
      "M2Z",
    ]);
  });

  it.each([
    [
      "a second colour",
      '<path d="M1Z" fill="#FF0000"/>',
      /not the icon colour/,
    ],
    ["an outline", '<path d="M1Z" stroke="#13193A"/>', /stroke/],
    [
      "a shape other than a path",
      '<circle cx="1" cy="1" r="1" fill="#13193A"/>',
      /<circle>/,
    ],
    [
      "a transform",
      '<path d="M1Z" transform="rotate(4)" fill="#13193A"/>',
      /transform/,
    ],
    [
      "a group inside a group",
      '<g opacity="0.4"><g><path d="M1Z" fill="#13193A"/></g></g>',
      /group inside a group/,
    ],
    [
      "a group that is never closed",
      '<g opacity="0.4"><path d="M1Z" fill="#13193A"/>',
      /never closed/,
    ],
  ])("refuses an icon with %s, and says why", (_, body, reason) => {
    expect(() => parseIconSvg(svg(body))).toThrow(reason);
  });

  it("refuses an icon that is not drawn on a 24-pixel grid", () => {
    const wide =
      '<svg width="32" height="32" viewBox="0 0 32 32" fill="none"><path d="M1Z" fill="#13193A"/></svg>';

    expect(() => parseIconSvg(wide)).toThrow(/24/);
  });

  it("refuses an icon with nothing in it", () => {
    expect(() => parseIconSvg(svg(""))).toThrow(/nothing/);
  });
});

describe("componentName", () => {
  it.each([
    ["magnifier", "MagnifierIcon"],
    ["arrow-up-1", "ArrowUp1Icon"],
    ["x", "XIcon"],
    ["ai-square-sparkle", "AiSquareSparkleIcon"],
  ])("names %s %s", (file, name) => {
    expect(componentName(file)).toBe(name);
  });
});
