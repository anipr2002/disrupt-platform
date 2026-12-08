import { clsx } from "clsx";
import {
  WORDMARK_OUTLINE,
  WORDMARK_PATH,
  WORDMARK_VIEW_BOX,
} from "./wordmark.generated";

/*
 * Hovering anything marked `group/brand` around the mark slides its two arms along
 * their own axes toward the bowl's tip, a gripper closing, and back on leave. The
 * owner asked for the mark and this motion as they are in the DisruptCAD app, so it
 * keeps that app's 500 ms rather than the 200 ms the rest of this one holds to; it
 * answers the pointer, never a key. Offsets are in the drawing's units (290 tall),
 * about two pixels at 24 px.
 */
const SLIDE =
  "transition-[translate] duration-500 ease-out-strong motion-reduce:transition-none";
const UPPER_ARM =
  "motion-safe:group-hover/brand:translate-x-[21px] motion-safe:group-hover/brand:translate-y-[19px]";
const LOWER_ARM =
  "motion-safe:group-hover/brand:translate-x-[22px] motion-safe:group-hover/brand:-translate-y-[17px] motion-safe:group-hover/brand:delay-[40ms]";

/** The brand's indigo: the outline round the mark and the word, and nowhere else. */
const INDIGO = "#6366f1";
/** A strut's face, its lit half, and the caps at its ends, inside that outline. */
const FACE = "#ffffff";
const LIT = "#c7d2fe";
const CAP = "#4338ca";

/**
 * The outline beyond each strut, in the drawing's units: 1.6 px at 24 px. The word's
 * is 2.3 px, but its letters are far heavier than a strut, and as thick an outline
 * swallows the struts' shape.
 */
const OUTLINE = 22;

interface Part {
  /** Where the rect sits: x, y and its own transform. */
  x?: string;
  y?: string;
  transform?: string;
  width: string;
  height: string;
  fill: string;
}

/** The three struts, lower arm first so the spine and then the upper arm lie over it. */
const STRUTS: { arm: "lower" | "spine" | "upper"; parts: Part[] }[] = [
  {
    arm: "lower",
    parts: [
      {
        x: "159.241",
        y: "111.537",
        width: "42",
        height: "170.874",
        transform: "rotate(51.2899 159.241 111.537)",
        fill: FACE,
      },
      {
        x: "172.374",
        y: "127.924",
        width: "21",
        height: "170.874",
        transform: "rotate(51.2899 172.374 127.924)",
        fill: LIT,
      },
      {
        width: "30.1668",
        height: "30.1668",
        transform:
          "matrix(0.994569 0.104077 -0.115038 0.993361 159.073 111.672)",
        fill: CAP,
      },
      {
        width: "30.1668",
        height: "30.1668",
        transform:
          "matrix(0.994569 0.104077 -0.115038 0.993361 25.7366 218.533)",
        fill: CAP,
      },
    ],
  },
  {
    arm: "spine",
    parts: [
      { x: "64", y: "28.8044", width: "42", height: "231.806", fill: FACE },
      { x: "85", y: "28.8044", width: "21", height: "231.806", fill: LIT },
      {
        width: "36.0087",
        height: "36.0087",
        transform: "matrix(0.589114 -0.80805 0.589114 0.80805 64 29.0968)",
        fill: CAP,
      },
      {
        width: "36.0087",
        height: "36.0087",
        transform: "matrix(0.589114 -0.80805 0.589114 0.80805 64 260.903)",
        fill: CAP,
      },
    ],
  },
  {
    arm: "upper",
    parts: [
      {
        x: "182.889",
        y: "152.464",
        width: "42",
        height: "185.721",
        transform: "rotate(132.532 182.889 152.464)",
        fill: FACE,
      },
      {
        x: "168.693",
        y: "167.939",
        width: "21",
        height: "185.721",
        transform: "rotate(132.532 168.693 167.939)",
        fill: LIT,
      },
      {
        width: "31.519",
        height: "31.519",
        transform:
          "matrix(0.0900575 0.995937 -0.999992 -0.00402519 182.717 152.306)",
        fill: CAP,
      },
      {
        width: "31.519",
        height: "31.519",
        transform:
          "matrix(0.0900575 0.995937 -0.999992 -0.00402519 45.8589 26.7589)",
        fill: CAP,
      },
    ],
  },
];

const MOTION = { lower: LOWER_ARM, spine: "", upper: UPPER_ARM };

/**
 * Disrupt's mark, 24 px tall with its outline unless given a height: a D of three struts, white with a lit
 * half and indigo end caps, inside the indigo outline the word has. Every strut's
 * outline is drawn before any face, so where struts cross they merge as the word's
 * letters do; each outline moves with its arm. The same drawing is the app's icon
 * (`src-tauri/icons/icon.svg`).
 */
export function BrandMark({
  className,
  working = false,
}: {
  /** Its height, 24 px (`h-6`) unless given. */
  className?: string;
  /** Whether the arms close and open in a loop: the app's sign that it is working. */
  working?: boolean;
}) {
  return (
    // biome-ignore lint/a11y/noSvgWithoutTitle: the name is written beside it
    <svg
      viewBox={`${14 - OUTLINE} ${-OUTLINE} ${176 + 2 * OUTLINE} ${290 + 2 * OUTLINE}`}
      fill="none"
      aria-hidden
      focusable="false"
      data-testid="brand-mark"
      data-working={working || undefined}
      className={clsx(
        "w-auto shrink-0 overflow-visible",
        className ?? "h-6",
        working && "brand-working",
      )}
    >
      {STRUTS.map(({ arm, parts }) => (
        <g
          key={`outline-${arm}`}
          data-outline={arm}
          data-motion={arm}
          className={clsx(SLIDE, MOTION[arm])}
        >
          {parts.map(({ fill, ...part }) => (
            <rect
              key={`${part.x}${part.transform}`}
              {...part}
              fill={INDIGO}
              stroke={INDIGO}
              strokeWidth={OUTLINE * 2}
              strokeLinejoin="round"
            />
          ))}
        </g>
      ))}
      {STRUTS.map(({ arm, parts }) => (
        <g
          key={arm}
          data-arm={arm === "spine" ? undefined : arm}
          data-motion={arm}
          className={clsx(SLIDE, MOTION[arm])}
        >
          {parts.map((part) => (
            <rect key={`${part.x}${part.transform}`} {...part} />
          ))}
        </g>
      ))}
    </svg>
  );
}

/**
 * Disrupt's name as its logo, 24 px tall: Allo at its heaviest and roundest, leaned
 * forward, white inside a thick indigo outline, as the owner's sticker-style reference
 * is. Outlines rather than text (`scripts/wordmark/make.py`), so the font itself never
 * ships and the name is drawn the same everywhere. Indigo here is the brand's, the one
 * place it does not mean live or selected.
 */
export function Wordmark({ className }: { className?: string }) {
  return (
    <svg
      viewBox={WORDMARK_VIEW_BOX}
      role="img"
      aria-label="Disrupt"
      focusable="false"
      data-testid="wordmark"
      className={clsx("h-6 w-auto shrink-0", className)}
    >
      <path
        d={WORDMARK_PATH}
        fill={FACE}
        stroke={INDIGO}
        strokeWidth={WORDMARK_OUTLINE * 2}
        strokeLinejoin="round"
        paintOrder="stroke fill"
      />
    </svg>
  );
}
