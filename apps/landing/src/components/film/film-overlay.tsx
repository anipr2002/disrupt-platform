"use client";

import { BorderBeam } from "border-beam";
import { BotAvatar } from "bot-avatars";
import { clsx } from "clsx";
import { type RefObject, useEffect, useRef, useState } from "react";
import { type OrbState, ThinkingOrb } from "thinking-orbs";
import { RANGE, RECORDING_S, recordingAt, TRACKS, trackX } from "~/lib/film";
import { Icon } from "../brand/icons";
import { Num, Topic } from "../cards/kit";
import { Cursor } from "../cursor";

/*
 * What the film shows as the page scrolls, drawn over it in its own pixels (1440 ×
 * 900) as the app draws the same: the range on the tracks and on the playback bar, the
 * range's menu, and the assistant's column. Each step plays its parts once, in turn
 * (`STEP_PARTS`), from when the page reaches it.
 */

/** The parts of each step, in ms: what `part` counts through. */
export const STEP_PARTS: readonly (readonly number[])[] = [
  [],
  // The pointer arrives at the range's start; Shift-drags to its end.
  [350, 900],
  // To Actions; pressed; the menu open; to Ask; pressed; the assistant opens; typed.
  [550, 160, 450, 650, 160, 350, 1300],
  // Thinking; each call; the answer coming.
  [900, 1000, 1000, 2200],
];

/** Each step's words, in the sidebar's empty dark below the app's own. */
const CAPTIONS = [
  {
    title: "A drive, played back.",
    body: null,
  },
  {
    title: "Choose a stretch.",
    body: "Shift-drag across the tracks. Play and Loop hold to it, and its ends are exact to the nanosecond.",
  },
  {
    title: "Ask about it.",
    body: "The range's menu hands it to the assistant, with what every topic did over it.",
  },
  {
    title: "Answered from the data.",
    body: "Your own Claude Code or Codex reads the recording through Disrupt's tools, and nothing else.",
  },
] as const;

const FROM_X = trackX(RANGE.from);
const TO_X = trackX(RANGE.to);
/** Where the pointer drags along the tracks, down the camera rows. */
const DRAG_Y = 744;

/** The playback bar's slider, shortened by the range's words, and where they sit. */
const BAR = { left: 486, right: 1290, top: 851, bottom: 892 } as const;
const SLIDER = { left: 491, right: 944 } as const;
const ACTIONS = { left: 1188, width: 72 } as const;
const ACTIONS_AT = {
  x: ACTIONS.left + ACTIONS.width / 2,
  y: (BAR.top + BAR.bottom) / 2,
};
/** The menu opens above Actions, its right edge on the button's. */
const MENU = {
  right: 1440 - (ACTIONS.left + ACTIONS.width),
  bottom: 900 - 856,
};
const MENU_ITEMS = [
  ["Zoom the tracks to it", "Z"],
  ["Copy its start and end", "Ctrl+C"],
  ["Mark it as an event", "Ctrl+E"],
  ["Export it to a new file", "Ctrl+Shift+E"],
  ["Export it as a video", ""],
  ["Ask the assistant about it", ""],
] as const;
/** The last row's middle, where the pointer presses Ask. */
const ASK_AT = { x: 1110, y: 900 - MENU.bottom - 4 - 16 };

/**
 * The app's page, the white inset inside its dark frame, as the film shows it: where
 * its right edge is, its top and foot, and how round its corners are.
 */
const PAGE = { right: 1431.5, top: 8, bottom: 892, radius: 10 } as const;

/**
 * Where the page's right edge moves to when the assistant's column opens in the
 * frame beside it, as the app makes room for it: about the 380 px the app gives the
 * column, put on the edge of the cameras so none is cut through.
 */
const NARROW = 1074;

/**
 * The app's dark frame round the page, as the browser draws the film's
 * (`--film-frame`, read off the playing video in `hero-film.tsx`).
 */
const FRAME_DARK = "var(--film-frame)";

/**
 * Parts of the page's two bars, cut from the film, that move left with
 * the page's edge: the bar's search, and Assistant, Timeline and the menu beside it;
 * the playback bar's speed and Loop. Each at `x`, `y` in the film, `w` × `h`.
 */
const MOVED = {
  search: { x: 734, y: 12, w: 178, h: 36, to: 652 },
  buttons: { x: 1204, y: 12, w: 222, h: 36, to: NARROW - 6 - 222 },
  speed: { x: 1282, y: 852, w: 144, h: 39, to: NARROW - 6 - 144 },
} as const;

const QUESTION = "Why does the car stop here?";

/**
 * The answer, from the drive's own numbers (`public/argo/drive.json`): its speed from
 * `tf` between the range's ends, and what each topic sent over it.
 */
const ANSWER: readonly (readonly ["text" | "num" | "topic", string])[] = [
  ["text", "It brakes to a stop. By"],
  ["topic", "tf"],
  ["text", ", the car slows from"],
  ["num", "8.5"],
  ["text", "m/s at"],
  ["num", "5.800"],
  ["text", "s to"],
  ["num", "0.3"],
  ["text", "m/s at"],
  ["num", "11.250"],
  ["text", "s, about"],
  ["num", "1.5"],
  ["text", "m/s², its heading steady to within"],
  ["num", "1°"],
  [
    "text",
    ", so it stops in its lane rather than turning. Nothing dropped out:",
  ],
  ["topic", "/LIDAR_TOP"],
  ["text", "sent"],
  ["num", "58"],
  ["text", "sweeps, at"],
  ["num", "10.0"],
  ["text", "Hz, and each camera"],
  ["num", "12"],
  ["text", "pictures."],
];

/** The answer cut into the words it streams in by, each kept with its kind. */
type Word = readonly ["text" | "num" | "topic", string];
const WORDS: readonly Word[] = ANSWER.flatMap(([kind, text]): Word[] =>
  kind === "text"
    ? text
        .split(" ")
        .filter(Boolean)
        .map((word): Word => [kind, word])
    : [[kind, text]],
);

const CALLS: readonly (readonly [tool: string, what: string, orb: OrbState])[] =
  [
    ["message", "tf from 5.800 to 11.600 s", "searching"],
    ["source", "every topic's messages over the slice", "searching"],
  ];

export function FilmOverlay({
  step,
  part,
  full,
  video,
}: {
  step: number;
  /** How far through its parts the step is (`STEP_PARTS`). */
  part: number;
  /** Whether the window fills the screen, so the words beside the app show. */
  full: boolean;
  video: RefObject<HTMLVideoElement | null>;
}) {
  const dragged = step > 1 || (step === 1 && part >= 2);
  const ranged = step >= 1;
  const menuOpen = step === 2 && part >= 2 && part < 5;
  const assistantOpen = step === 3 || (step === 2 && part >= 5);

  // Where the pointer is, and whether it presses.
  let cursor: { x: number; y: number; pressed: boolean } | null = null;
  if (step === 1 && part < 2)
    cursor = {
      x: part === 0 ? FROM_X : TO_X,
      y: DRAG_Y,
      pressed: part === 1,
    };
  else if (step === 2 && part < 5)
    cursor =
      part < 3
        ? { ...ACTIONS_AT, pressed: part === 1 }
        : { ...ASK_AT, pressed: part === 4 };

  return (
    <div className="pointer-events-none absolute inset-0 overflow-hidden">
      {ranged && <RangeOnTracks grown={step > 1 || part >= 1} />}
      {ranged && (
        <RangeOnBar shown={dragged} narrow={assistantOpen} video={video} />
      )}
      <RangeMenuDrawn open={menuOpen} highlighted={part >= 4} />
      {assistantOpen && <TopBarNarrowed video={video} />}
      <AssistantColumn open={assistantOpen} step={step} part={part} />
      <Cursor
        x={cursor?.x ?? ASK_AT.x}
        y={cursor?.y ?? ASK_AT.y}
        pressed={cursor?.pressed ?? false}
        hidden={cursor === null}
        ink="dark"
      />
      <Caption step={step} shown={full} />
    </div>
  );
}

/**
 * The range on the timeline as the app draws it: a band on the ruler and a faint one
 * through the tracks, between its two ends in indigo. It grows with the pointer.
 */
function RangeOnTracks({ grown }: { grown: boolean }) {
  const width = grown ? TO_X - FROM_X : 0;
  return (
    <div
      aria-hidden
      className="absolute transition-[width] duration-[900ms] ease-[cubic-bezier(0.65,0,0.35,1)]"
      style={{
        left: FROM_X,
        top: TRACKS.rulerTop,
        height: TRACKS.bottom - TRACKS.rulerTop,
        width,
      }}
    >
      <div
        className="absolute inset-x-0 top-0 bg-[rgb(99_102_241/0.14)]"
        style={{ height: TRACKS.rulerBottom - TRACKS.rulerTop }}
      />
      <div
        className="absolute inset-x-0 bottom-0 bg-[rgb(99_102_241/0.06)]"
        style={{ top: TRACKS.rulerBottom - TRACKS.rulerTop }}
      />
      <div className="absolute inset-y-0 left-0 w-px bg-indigo-500" />
      <div className="absolute inset-y-0 right-0 w-px bg-indigo-500" />
    </div>
  );
}

/**
 * The playback bar with a range: its slider shortened to make room for the range's
 * ends, length and menu, and its head following the film, read every frame.
 */
function RangeOnBar({
  shown,
  narrow,
  video,
}: {
  shown: boolean;
  /** Whether the page has narrowed for the assistant's column. */
  narrow: boolean;
  video: RefObject<HTMLVideoElement | null>;
}) {
  const head = useRef<HTMLDivElement>(null);
  const fill = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let frame = 0;
    const draw = () => {
      const film = video.current;
      if (film && head.current && fill.current) {
        const share = Math.min(
          1,
          Math.max(0, recordingAt(film.currentTime) / RECORDING_S),
        );
        head.current.style.left = `${share * 100}%`;
        fill.current.style.width = `${share * 100}%`;
      }
      frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(frame);
  }, [video]);
  const from = (RANGE.from / RECORDING_S) * 100;
  const to = (RANGE.to / RECORDING_S) * 100;
  // Narrowed, the bar ends at the page's new edge, its speed and Loop moved with it.
  const right = narrow ? NARROW : BAR.right;
  return (
    <div
      aria-hidden
      className={clsx(
        "absolute flex items-center bg-white text-[13px] tracking-tight text-zinc-500 transition-opacity duration-200",
        shown ? "opacity-100" : "opacity-0",
      )}
      style={{
        left: BAR.left,
        top: BAR.top,
        width: right - BAR.left,
        height: BAR.bottom - BAR.top,
      }}
    >
      <div
        className="relative h-4 min-w-0 flex-1"
        style={{ marginLeft: SLIDER.left - BAR.left }}
      >
        <div className="absolute inset-x-0 top-1/2 h-1 -translate-y-1/2 rounded-full bg-zinc-100" />
        <div
          className="absolute top-1/2 h-2 -translate-y-1/2 rounded-full bg-indigo-500/25"
          style={{ left: `${from}%`, width: `${to - from}%` }}
        />
        <div
          ref={fill}
          className="absolute top-1/2 left-0 h-1 -translate-y-1/2 rounded-full bg-indigo-500"
        />
        <div
          ref={head}
          className="absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-indigo-500 shadow-[0_0_0_2px_white]"
        />
      </div>
      <div className="ml-3 flex shrink-0 items-center gap-0.5">
        {/* The app drops the word when the bar is narrow. */}
        {!narrow && <span className="mr-1.5">Range</span>}
        <Num className="text-zinc-900">5.800–11.600</Num>
        <Num className="mr-1.5 ml-1.5">5.800 s</Num>
        <span
          className="flex h-6 shrink-0 items-center justify-center gap-1 rounded-full pr-1.5 pl-2.5 text-xs font-medium text-zinc-700 shadow-[0_0_0_1px_rgba(0,0,0,0.07),0_1px_2px_rgba(0,0,0,0.04)]"
          style={{ width: ACTIONS.width }}
        >
          Actions
          <Icon name="arrow-down-2" className="size-3 text-zinc-400" />
        </span>
        <span className="grid size-7 place-items-center text-zinc-600">
          <Icon name="x" className="size-3.5" />
        </span>
      </div>
      {narrow && (
        <FilmCut
          part={MOVED.speed}
          video={video}
          className="relative ml-1 shrink-0"
          style={{ marginRight: NARROW - MOVED.speed.to - MOVED.speed.w }}
        />
      )}
    </div>
  );
}

/**
 * The page's bar once the page has narrowed: its search and its buttons moved left
 * with the page's edge, as the app lays the bar out again, over what was there.
 */
function TopBarNarrowed({
  video,
}: {
  video: RefObject<HTMLVideoElement | null>;
}) {
  const { search, buttons } = MOVED;
  return (
    <div
      aria-hidden
      className="absolute bg-white"
      style={{
        left: 630,
        top: search.y,
        width: NARROW - 630,
        height: search.h,
      }}
    >
      <FilmCut
        part={search}
        video={video}
        className="absolute top-0"
        style={{ left: search.to - 630 }}
      />
      <FilmCut
        part={buttons}
        video={video}
        className="absolute top-0"
        style={{ left: buttons.to - 630 }}
      />
    </div>
  );
}

/**
 * A part of the film, `part.w` × `part.h` from `part.x`, `part.y`, copied from the
 * playing video once it has a frame. Copied from the video rather than its poster, so
 * the browser draws it as it draws the film around it: the same greys, the same
 * softness. Only parts that never change while it plays are moved this way.
 */
function FilmCut({
  part,
  video,
  className,
  style,
}: {
  part: { x: number; y: number; w: number; h: number };
  video: RefObject<HTMLVideoElement | null>;
  className?: string;
  style?: React.CSSProperties;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const film = video.current;
    const target = canvas.current;
    if (!film || !target) return;
    const draw = () => {
      const k = film.videoWidth / 1440;
      if (!k) return;
      target.width = Math.round(part.w * k);
      target.height = Math.round(part.h * k);
      target
        .getContext("2d")
        ?.drawImage(
          film,
          part.x * k,
          part.y * k,
          part.w * k,
          part.h * k,
          0,
          0,
          target.width,
          target.height,
        );
    };
    if (film.readyState >= 2) draw();
    else film.addEventListener("loadeddata", draw, { once: true });
    return () => film.removeEventListener("loadeddata", draw);
  }, [video, part]);
  return (
    <canvas
      ref={canvas}
      className={clsx("bg-white", className)}
      style={{ width: part.w, height: part.h, ...style }}
    />
  );
}

/** The range's menu, open above Actions, as the app's dropdowns draw it. */
function RangeMenuDrawn({
  open,
  highlighted,
}: {
  open: boolean;
  highlighted: boolean;
}) {
  return (
    <div
      aria-hidden
      className={clsx(
        "absolute w-[272px] origin-bottom-right rounded-2xl bg-white p-1 text-[13px] tracking-tight text-zinc-700 shadow-[0_0_0_1px_rgba(0,0,0,0.06),0_4px_12px_rgba(0,0,0,0.06),0_16px_40px_rgba(0,0,0,0.08)] transition-[opacity,scale] ease-[cubic-bezier(0.23,1,0.32,1)]",
        open
          ? "scale-100 opacity-100 duration-150"
          : "scale-95 opacity-0 duration-100",
      )}
      style={{ right: MENU.right, bottom: MENU.bottom }}
    >
      {MENU_ITEMS.map(([label, keys], i) => (
        <div
          key={label}
          className={clsx(
            "flex min-h-8 items-center gap-2 rounded-xl px-2.5 py-1.5",
            highlighted &&
              i === MENU_ITEMS.length - 1 &&
              "bg-zinc-100 text-zinc-900",
          )}
        >
          {label}
          {keys && (
            <span className="ml-auto pl-4 text-[12px] text-zinc-400">
              {keys}
            </span>
          )}
        </div>
      ))}
    </div>
  );
}

/**
 * The assistant's column, dark as the app's frame, slid in over the page's right:
 * the slice and the question in its box, then sent, the calls it makes, and the
 * answer as it comes.
 */
function AssistantColumn({
  open,
  step,
  part,
}: {
  open: boolean;
  step: number;
  part: number;
}) {
  const sent = step === 3;
  // While asking: how much of the question is typed.
  const typing = step === 2 && part === 6;
  const typed = sent || (step === 2 && part > 6);
  const answering = sent && part < 4;
  const [letters, setLetters] = useState(0);
  const [words, setWords] = useState(0);

  useEffect(() => {
    if (!typing) {
      setLetters(typed ? QUESTION.length : 0);
      return;
    }
    setLetters(0);
    const each = STEP_PARTS[2]?.[6] ?? 1300;
    const timer = window.setInterval(
      () => setLetters((n) => Math.min(QUESTION.length, n + 1)),
      each / (QUESTION.length + 4),
    );
    return () => window.clearInterval(timer);
  }, [typing, typed]);

  const streaming = sent && part === 3;
  useEffect(() => {
    if (!streaming) {
      setWords(sent && part > 3 ? WORDS.length : 0);
      return;
    }
    setWords(0);
    const each = STEP_PARTS[3]?.[3] ?? 2200;
    const timer = window.setInterval(
      () => setWords((n) => Math.min(WORDS.length, n + 1)),
      each / (WORDS.length + 6),
    );
    return () => window.clearInterval(timer);
  }, [streaming, sent, part]);

  return (
    <div
      aria-hidden
      className={clsx(
        "surface-dark absolute inset-y-0 right-0 text-[13px] leading-[1.55] transition-transform duration-300 ease-[cubic-bezier(0.23,1,0.32,1)]",
        // Shut, its edge lies on the page's own, so the corners it carries are the page's.
        open ? "translate-x-0" : "translate-x-[var(--shut)]",
      )}
      style={
        {
          left: NARROW,
          background: FRAME_DARK,
          "--shut": `${PAGE.right - NARROW}px`,
        } as React.CSSProperties
      }
    >
      {/* The page's right corners, rounded into the frame at its new edge. Each
        reaches a pixel past the page and under the column, so the soft edges there
        never meet as a grey line. */}
      <span
        className="absolute"
        style={{
          left: -PAGE.radius,
          top: PAGE.top - 1,
          width: PAGE.radius + 1,
          height: PAGE.radius + 1,
          background: `radial-gradient(circle at 0 100%, transparent ${PAGE.radius - 0.5}px, ${FRAME_DARK} ${PAGE.radius}px)`,
        }}
      />
      <span
        className="absolute"
        style={{
          left: -PAGE.radius,
          top: PAGE.bottom - PAGE.radius,
          width: PAGE.radius + 1,
          height: PAGE.radius + 1,
          background: `radial-gradient(circle at 0 0, transparent ${PAGE.radius - 0.5}px, ${FRAME_DARK} ${PAGE.radius}px)`,
        }}
      />
      <div
        className={clsx(
          "flex size-full flex-col transition-opacity",
          open
            ? "opacity-100 delay-150 duration-150"
            : "opacity-0 duration-100",
        )}
      >
        <div className="flex h-14 shrink-0 items-center gap-2.5 pt-1 pr-2 pl-4">
          <BotAvatar
            type="mech"
            size={28}
            theme="dark"
            state={answering ? "working" : "default"}
            paused={!open}
            aria-hidden
          />
          <div className="flex min-w-0 flex-1 flex-col leading-tight">
            <span
              className={clsx(
                "text-[13px] font-medium tracking-tighter text-zinc-900",
                answering && "shimmer",
              )}
            >
              {answering ? "Working" : "Assistant"}
            </span>
            <span className="text-[11.5px] text-zinc-400">
              Claude Code · Opus 5.5
            </span>
          </div>
          <span className="grid size-8 place-items-center text-zinc-500">
            <Icon name="plus" className="size-4" />
          </span>
          <span className="grid size-8 place-items-center text-zinc-500">
            <Icon name="x" className="size-4" />
          </span>
        </div>

        <div className="min-h-0 flex-1 overflow-hidden px-4 pt-2">
          {sent && (
            <div className="flex flex-col gap-4">
              <div className="flex max-w-[85%] flex-col items-end gap-1 self-end">
                <SliceChip />
                <p className="rounded-2xl bg-zinc-100 px-3 py-1.5 text-zinc-900">
                  {QUESTION}
                </p>
              </div>
              <ul className="flex flex-col text-[12px]">
                {part === 0 && (
                  <li className="flex h-7 items-center gap-2">
                    <Orb state="breathing" />
                    <span className="shimmer">Thinking</span>
                  </li>
                )}
                {CALLS.map(([tool, what, orb], i) =>
                  part > i ? (
                    <li
                      key={what}
                      className="swap-in flex h-7 items-center gap-2"
                    >
                      {part === i + 1 ? (
                        <Orb state={orb} />
                      ) : (
                        <Icon
                          name="check"
                          className="size-4 shrink-0 text-zinc-400"
                        />
                      )}
                      <Topic className="text-[11.5px] text-zinc-500">
                        {tool}
                      </Topic>
                      <span className="truncate text-zinc-400">{what}</span>
                    </li>
                  ) : null,
                )}
              </ul>
              <p className="text-[13.5px] leading-[1.6] text-zinc-800">
                {WORDS.slice(0, words).map(([kind, word], i) => (
                  // biome-ignore lint/suspicious/noArrayIndexKey: the words never move
                  <span key={i}>
                    {/* Punctuation leans on the word before it. */}
                    {i > 0 && !/^[,.:]/.test(word) && " "}
                    {kind === "num" ? (
                      <Num>{word}</Num>
                    ) : kind === "topic" ? (
                      <Topic className="text-[12.5px]">{word}</Topic>
                    ) : (
                      word
                    )}
                  </span>
                ))}
              </p>
            </div>
          )}
        </div>

        <div className="shrink-0 px-3 pb-3">
          <BorderBeam
            size="md"
            colorVariant="ocean"
            theme="dark"
            strength={0.85}
            active={answering && open}
          >
            <div className="flex flex-col rounded-[22px] bg-white p-2 shadow-[0_0_0_1px_rgb(255_255_255/0.1)]">
              {!sent && step === 2 && part >= 5 && (
                <div className="flex px-1 pb-1">
                  <SliceChip removable />
                </div>
              )}
              <div className="min-h-11 px-2 pt-1 text-zinc-400">
                {letters > 0 && !sent ? (
                  <span className="text-zinc-900">
                    {QUESTION.slice(0, letters)}
                    {typing && (
                      <span className="caret ml-px inline-block h-[15px] w-px translate-y-[3px] bg-zinc-900" />
                    )}
                  </span>
                ) : sent ? (
                  "Ask more"
                ) : (
                  "Ask Claude Code about this slice"
                )}
              </div>
              <div className="flex items-center gap-1">
                <span className="flex-1" />
                <span className="flex h-7 items-center rounded-full px-2.5 text-[12px] text-zinc-500">
                  Opus 5.5
                </span>
                <span
                  className={clsx(
                    "grid size-8 place-items-center rounded-full transition-colors duration-150",
                    answering
                      ? "bg-zinc-100 text-zinc-900"
                      : "bg-zinc-900 text-white",
                  )}
                >
                  {answering ? (
                    <span className="size-2.5 rounded-[2px] bg-current" />
                  ) : (
                    <Icon name="arrow-up-1" className="size-4" />
                  )}
                </span>
              </div>
            </div>
          </BorderBeam>
        </div>
      </div>
    </div>
  );
}

/** The slice handed over: its length, the recording, and where it starts. */
function SliceChip({ removable = false }: { removable?: boolean }) {
  return (
    <span className="inline-flex h-7 max-w-full items-center gap-1.5 rounded-full bg-zinc-100 pr-1 pl-2.5 text-xs text-zinc-600">
      <span className="shrink-0 text-zinc-900">
        <Num>5.800</Num> s
      </span>
      <span className="truncate">Example 023 AV Argo 2.mcap</span>
      <Num className="shrink-0 text-zinc-400">5.800</Num>
      {removable ? (
        <span className="grid size-5 shrink-0 place-items-center text-zinc-400">
          <Icon name="x" className="size-3" />
        </span>
      ) : (
        <span className="w-1" />
      )}
    </span>
  );
}

/** The assistant's orb at the size of a line of text, as the app shows it. */
function Orb({ state }: { state: OrbState }) {
  return (
    <span
      aria-hidden="true"
      className="-my-0.5 grid size-4 shrink-0 place-items-center"
    >
      <ThinkingOrb state={state} size={20} theme="dark" aria-hidden />
    </span>
  );
}

/**
 * What the step shows, in words, in the sidebar's empty dark under the app's own
 * items: the steps as marks, the one showing lit, then its title and a line.
 */
function Caption({ step, shown }: { step: number; shown: boolean }) {
  const caption = CAPTIONS[step] ?? CAPTIONS[0];
  return (
    <div
      className={clsx(
        "absolute bottom-10 left-[26px] w-[172px] transition-opacity duration-200",
        shown ? "opacity-100" : "opacity-0",
      )}
    >
      <div aria-hidden className="mb-4 flex gap-1">
        {CAPTIONS.map((c, i) => (
          <span
            key={c.title}
            className={clsx(
              "h-0.5 w-4 rounded-full transition-colors duration-200",
              i === step ? "bg-white" : "bg-white/20",
            )}
          />
        ))}
      </div>
      <div key={step} className="swap-in" aria-live="polite">
        <p className="text-[15px] leading-[1.3] font-medium tracking-[-0.015em] text-white">
          {caption.title}
        </p>
        <p className="mt-1.5 text-[13px] leading-[1.45] text-zinc-400">
          {caption.body ?? (
            <>
              An example recording from{" "}
              <a
                href="https://www.argoverse.org/av2.html"
                className="pointer-events-auto underline decoration-zinc-600 underline-offset-[3px] transition-colors duration-150 hover:text-white hover:decoration-current"
              >
                Argoverse 2
              </a>
              , through Pittsburgh, under{" "}
              <a
                href="https://creativecommons.org/licenses/by-nc-sa/4.0/"
                className="pointer-events-auto underline decoration-zinc-600 underline-offset-[3px] transition-colors duration-150 hover:text-white hover:decoration-current"
              >
                CC BY-NC-SA 4.0
              </a>
              .
            </>
          )}
        </p>
      </div>
    </div>
  );
}
