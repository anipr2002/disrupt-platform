/**
 * The sidebar's collapse button: a window with its left column shaded and an arrow
 * pointing into it. Drawn by hand, the one icon outside the Neaticons set, because the
 * owner asked for the same trigger as their saas-starter's sidebar
 * (`components/serena/icons.tsx`). It is two-tone, as the bulk set is, and turned
 * 180° once the sidebar is collapsed, so the arrow points the way it will open.
 */

import type { SVGProps } from "react";

export function SidebarCollapseIcon(props: SVGProps<SVGSVGElement>) {
  return (
    // biome-ignore lint/a11y/noSvgWithoutTitle: the button it sits in carries the name
    <svg
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      aria-hidden
      focusable="false"
      data-icon="sidebar-collapse"
      {...props}
    >
      <path
        opacity="0.25"
        d="M2 4.33333V11.6667C2 12.9553 3.04467 14 4.33333 14H6V2H4.33333C3.04467 2 2 3.04467 2 4.33333Z"
        fill="currentColor"
      />
      <path
        d="M2 4.33333C2 3.04467 3.04467 2 4.33333 2H11.6667C12.9553 2 14 3.04467 14 4.33333V11.6667C14 12.9553 12.9553 14 11.6667 14H4.33333C3.04467 14 2 12.9553 2 11.6667V4.33333Z"
        stroke="currentColor"
      />
      <path d="M6 2V14" stroke="currentColor" />
      <path
        d="M10.5 9.66667L9.03557 8.43887C8.76597 8.21294 8.76597 7.78674 9.03557 7.56074L10.5 6.33334"
        stroke="currentColor"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
