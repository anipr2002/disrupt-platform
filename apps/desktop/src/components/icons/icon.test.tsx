import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { createIcon } from "./icon";

const Sample = createIcon("sample", [
  { kind: "path", d: "M1Z", opacity: 1, evenOdd: true },
  {
    kind: "group",
    opacity: 0.4,
    children: [{ kind: "path", d: "M2Z", opacity: 1, evenOdd: false }],
  },
]);

const html = (element: React.ReactElement) => renderToStaticMarkup(element);

describe("an icon", () => {
  it("is drawn in the colour of the text around it", () => {
    expect(html(<Sample />)).toContain('fill="currentColor"');
  });

  it("names no colour of its own", () => {
    expect(html(<Sample />)).not.toMatch(/#[0-9a-f]{3,6}/i);
  });

  it("keeps the lighter tone of a group", () => {
    expect(html(<Sample />)).toContain('<g opacity="0.4">');
  });

  it("keeps the even-odd rule where the icon needs it", () => {
    expect(html(<Sample />)).toContain('fill-rule="evenodd"');
  });

  it("is hidden from screen readers by default, since a label always goes with it", () => {
    expect(html(<Sample />)).toContain('aria-hidden="true"');
  });

  it("can be given a name to be read out when it stands alone", () => {
    const markup = html(
      <Sample aria-hidden={false} aria-label="Search" role="img" />,
    );

    expect(markup).toMatch(/aria-label="Search"/);
    expect(markup).not.toContain('aria-hidden="true"');
  });

  it("takes a class, so its size and colour are set like any other element", () => {
    expect(html(<Sample className="size-4 text-zinc-400" />)).toContain(
      'class="size-4 text-zinc-400"',
    );
  });

  it("says which icon it is, for finding it in the page", () => {
    expect(html(<Sample />)).toContain('data-icon="sample"');
  });
});
