/**
 * Draws an icon from the shapes `parse-svg.ts` read out of it.
 */

import type { SVGProps } from "react";
import { componentName, type IconPath, type IconShape } from "./parse-svg";

export type IconProps = SVGProps<SVGSVGElement>;

function Path({ path }: { path: IconPath }) {
  return (
    <path
      d={path.d}
      opacity={path.opacity === 1 ? undefined : path.opacity}
      fillRule={path.evenOdd ? "evenodd" : undefined}
      clipRule={path.evenOdd ? "evenodd" : undefined}
    />
  );
}

/**
 * A component that draws one icon at 24 pixels, in the colour of the text around it.
 * Set its size and colour with a class, as for any other element.
 */
export function createIcon(name: string, shapes: readonly IconShape[]) {
  function Icon(props: IconProps) {
    return (
      // biome-ignore lint/a11y/noSvgWithoutTitle: hidden by default because a label always goes with it; an icon that stands alone is given aria-label and role="img"
      <svg
        width="24"
        height="24"
        viewBox="0 0 24 24"
        fill="currentColor"
        aria-hidden
        focusable="false"
        data-icon={name}
        {...props}
      >
        {shapes.map((shape, i) =>
          shape.kind === "path" ? (
            // biome-ignore lint/suspicious/noArrayIndexKey: an icon's shapes never change order
            <Path key={i} path={shape} />
          ) : (
            // biome-ignore lint/suspicious/noArrayIndexKey: as above
            <g key={i} opacity={shape.opacity}>
              {shape.children.map((path, j) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: as above
                <Path key={j} path={path} />
              ))}
            </g>
          ),
        )}
      </svg>
    );
  }
  Icon.displayName = componentName(name);
  return Icon;
}
