/**
 * Reads an icon exported from Figma into shapes that can be drawn in any colour.
 *
 * The icons use exactly one colour, with some parts in a lighter tone. That colour is
 * dropped here; the drawing code fills with the text colour around the icon instead,
 * so an icon is grey where its label is grey and indigo where its button is selected.
 *
 * The parser only accepts what the icon set actually contains, and throws on
 * anything else. An export that has changed shape fails loudly instead of quietly
 * drawing the wrong thing.
 */

/** The one colour every exported icon uses. */
const INK = "#13193A";

export type IconPath = {
  kind: "path";
  d: string;
  /** 1 for the main tone, less for the lighter one. */
  opacity: number;
  /** Filled by the even-odd rule, which leaves holes where the outline crosses itself. */
  evenOdd: boolean;
};

export type IconGroup = {
  kind: "group";
  /** Applied to the group as a whole, so where its paths overlap they do not darken. */
  opacity: number;
  children: IconPath[];
};

export type IconShape = IconPath | IconGroup;

/** The attributes of one tag, by name. */
function attributes(tag: string): Map<string, string> {
  const found = new Map<string, string>();
  for (const [, name, value] of tag.matchAll(/([a-zA-Z:-]+)="([^"]*)"/g)) {
    found.set(name, value);
  }
  return found;
}

function readPath(tag: string): IconPath {
  const attrs = attributes(tag);
  for (const name of attrs.keys()) {
    if (!["d", "fill", "opacity", "fill-rule", "clip-rule"].includes(name)) {
      throw new Error(
        `a path has an attribute the converter does not handle: ${name}`,
      );
    }
  }
  const d = attrs.get("d");
  if (!d) throw new Error("a path has no outline");
  if (attrs.get("fill")?.toUpperCase() !== INK) {
    throw new Error(
      `a path is filled with ${attrs.get("fill")}, not the icon colour`,
    );
  }
  return {
    kind: "path",
    d,
    opacity: Number(attrs.get("opacity") ?? 1),
    evenOdd: attrs.get("fill-rule") === "evenodd",
  };
}

/** The shapes of an icon exported from Figma, in the order they are drawn. */
export function parseIconSvg(svg: string): IconShape[] {
  const root = attributes(svg.match(/<svg\b[^>]*>/)?.[0] ?? "");
  if (root.get("viewBox") !== "0 0 24 24") {
    throw new Error(
      `an icon must be drawn on a 24-pixel grid, not ${root.get("viewBox")}`,
    );
  }
  const body = svg
    .replace(/^[\s\S]*?<svg\b[^>]*>/, "")
    .replace(/<\/svg>\s*$/, "");

  const shapes: IconShape[] = [];
  let group: IconGroup | null = null;
  for (const [tag] of body.matchAll(/<[^>]+>/g)) {
    const name = tag.match(/^<\/?([a-zA-Z]+)/)?.[1];
    if (name === "path") {
      const path = readPath(tag);
      if (group) group.children.push(path);
      else shapes.push(path);
    } else if (name === "g" && tag.startsWith("</")) {
      if (!group) throw new Error("a group closes that was never opened");
      shapes.push(group);
      group = null;
    } else if (name === "g") {
      if (group) throw new Error("a group inside a group is not handled");
      const attrs = attributes(tag);
      if ([...attrs.keys()].some((key) => key !== "opacity")) {
        throw new Error("a group has an attribute other than opacity");
      }
      group = {
        kind: "group",
        opacity: Number(attrs.get("opacity") ?? 1),
        children: [],
      };
    } else {
      throw new Error(`the converter does not handle <${name}>`);
    }
  }
  if (group) throw new Error("a group is never closed");
  if (shapes.length === 0) throw new Error("the icon has nothing in it");
  return shapes;
}

/** The name an icon's component is exported under: `arrow-up-1` becomes `ArrowUp1Icon`. */
export function componentName(file: string): string {
  const words = file.split("-").filter(Boolean);
  return `${words.map((word) => word[0].toUpperCase() + word.slice(1)).join("")}Icon`;
}
