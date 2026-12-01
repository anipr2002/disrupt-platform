/**
 * Two sparkles, one filled: the mark for asking the assistant. Drawn by hand, outside
 * the Neaticons set, because the owner asked for the same button as their Serena
 * apps' "Ask AI" (replyten, `packages/ui/src/components/serena/icons.tsx`). Two-tone,
 * as the bulk set is.
 */

import type { SVGProps } from "react";

const SMALL =
  "M5.15411 8.2674L6.375 6L7.59593 8.2674C7.9125 8.85533 8.39467 9.3375 8.9826 9.65407L11.25 10.875L8.9826 12.0959C8.39467 12.4125 7.9125 12.8947 7.59593 13.4826L6.375 15.75L5.15411 13.4826C4.83751 12.8947 4.35535 12.4125 3.76737 12.0959L1.5 10.875L3.76737 9.65407C4.35535 9.3375 4.83751 8.85533 5.15411 8.2674Z";
const LARGE =
  "M12.2797 3.81972L13.125 2.25L13.9703 3.81972C14.1894 4.22677 14.5232 4.56059 14.9302 4.77977L16.5 5.625L14.9302 6.47023C14.5232 6.68941 14.1894 7.02322 13.9703 7.43028L13.125 9L12.2797 7.43028C12.0606 7.02322 11.7268 6.68941 11.3198 6.47023L9.75 5.625L11.3198 4.77977C11.7268 4.56059 12.0606 4.22677 12.2797 3.81972Z";

export function AskSparkleIcon(props: SVGProps<SVGSVGElement>) {
  return (
    // biome-ignore lint/a11y/noSvgWithoutTitle: the control it sits in carries the name
    <svg
      width="16"
      height="16"
      viewBox="0 0 18 18"
      fill="none"
      aria-hidden
      focusable="false"
      data-icon="ask-sparkle"
      {...props}
    >
      <path opacity="0.45" d={SMALL} fill="currentColor" />
      <path
        d={LARGE}
        stroke="currentColor"
        strokeWidth="1.125"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d={SMALL}
        stroke="currentColor"
        strokeWidth="1.125"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
