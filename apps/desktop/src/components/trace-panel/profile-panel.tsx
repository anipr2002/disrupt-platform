"use client";

import { clsx } from "clsx";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  type FlameBlock,
  type FrameNode,
  flameLayout,
  focusOn,
  totalSamples,
} from "@/lib/charts/flame";
import type { DataLink } from "@/lib/datalink/client";
import { SERIES_COLORS, towardsWhite } from "@/lib/workbench/palette";
import { FOCUS, NUMBER } from "../ui/styles";

/** The stretch of time on screen, which the profile describes. */
export interface ShownWindow {
  t0Ns: bigint;
  t1Ns: bigint;
  following: boolean;
}

interface Props {
  link: DataLink;
  /** Kept up to date by the plots' drawing loop. */
  windowRef: React.RefObject<ShownWindow | null>;
  onError: (message: string) => void;
}

const ROW = 22;
/** How often a live profile is asked for again. */
const LIVE_EVERY_MS = 500;
/** Frames narrower than this share of the width are left out, with what they call. */
const NARROWEST = 0.002;

const COUNT = new Intl.NumberFormat("en-US");
const SHARE = new Intl.NumberFormat("en-US", { maximumFractionDigits: 1 });

/**
 * "Where the time goes": a flame graph of the robot's software over the stretch of
 * time the plots are showing.
 *
 * Each row is called by the row above, and a block's width is its share of the
 * samples. Each program keeps one colour, paler for deeper calls. Pointing at a block
 * says what it is above the graph instead of covering the graph with a tooltip;
 * clicking it zooms in, and the trail above zooms back out.
 */
export function ProfilePanel({ link, windowRef, onError }: Props) {
  const [shown, setShown] = useState<{
    root: FrameNode;
    t0Ns: bigint;
    t1Ns: bigint;
  } | null>(null);
  const [zoom, setZoom] = useState<string[]>([]);
  const [pointed, setPointed] = useState<FlameBlock | null>(null);
  /** Each program keeps the colour it was first given, however the ranking changes. */
  const colours = useRef(new Map<string, string>());

  // Asks for the profile of the window on screen: again every half second while it
  // follows new data, and whenever a paused window moves.
  useEffect(() => {
    let current = true;
    let asking = false;
    let asked = "";
    const check = () => {
      const window = windowRef.current;
      if (!window || asking) return;
      const key = window.following
        ? `live|${Math.floor(Date.now() / LIVE_EVERY_MS)}`
        : `${window.t0Ns}|${window.t1Ns}`;
      if (key === asked) return;
      asked = key;
      asking = true;
      const { t0Ns, t1Ns } = window;
      link
        .profile({ t0Ns, t1Ns })
        .then((root) => {
          if (current) setShown({ root, t0Ns, t1Ns });
        })
        .catch((error: unknown) => {
          if (current)
            onError(error instanceof Error ? error.message : String(error));
        })
        .finally(() => {
          asking = false;
        });
    };
    check();
    const timer = setInterval(check, 100);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link, windowRef, onError]);

  const focused = useMemo(
    () => (shown ? focusOn(shown.root, zoom) : null),
    [shown, zoom],
  );
  const blocks = useMemo(
    () => (focused ? flameLayout(focused.node, { minWidth: NARROWEST }) : []),
    [focused],
  );
  const all = shown ? totalSamples(shown.root) : 0;
  const rows = blocks.reduce((most, b) => Math.max(most, b.depth + 1), 0);

  const colourOf = (block: FlameBlock) => {
    const path = [...(focused?.path ?? []), ...block.path];
    const program = path[0];
    if (!program) return "#f4f4f5";
    let colour = colours.current.get(program);
    if (!colour) {
      colour = SERIES_COLORS[colours.current.size % SERIES_COLORS.length];
      colours.current.set(program, colour);
    }
    return towardsWhite(colour, Math.min(0.5 + path.length * 0.08, 0.85));
  };

  const trail = ["all", ...(focused?.path ?? [])];

  return (
    <section
      aria-label="Where the time goes"
      data-t0-ns={shown ? String(shown.t0Ns) : undefined}
      data-t1-ns={shown ? String(shown.t1Ns) : undefined}
      className="flex h-64 shrink-0 flex-col border-t border-zinc-100"
    >
      <header className="flex items-baseline gap-4 px-6 pt-3 pb-2">
        <h2 className="text-[13px] font-semibold tracking-tighter text-zinc-900">
          Where the time goes
        </h2>
        <nav aria-label="Zoom" className="flex items-center gap-1 text-[13px]">
          {trail.map((name, index) => {
            const last = index === trail.length - 1;
            return (
              <span
                key={`${index}:${name}`}
                className="flex items-center gap-1"
              >
                {index > 0 && (
                  <span aria-hidden className="text-zinc-300">
                    ›
                  </span>
                )}
                <button
                  type="button"
                  aria-current={last ? "location" : undefined}
                  onClick={() => setZoom((focused?.path ?? []).slice(0, index))}
                  className={clsx(
                    "rounded",
                    FOCUS,
                    last
                      ? "text-zinc-900"
                      : "text-zinc-500 hover:text-zinc-900",
                  )}
                >
                  {name}
                </button>
              </span>
            );
          })}
        </nav>
        <p
          data-testid="flame-details"
          className="ml-auto truncate text-[13px] text-zinc-500"
        >
          {pointed && all > 0 && (
            <>
              <span className="text-zinc-900">{pointed.name}</span>:{" "}
              <span className={NUMBER}>{COUNT.format(pointed.value)}</span>{" "}
              samples,{" "}
              <span className={NUMBER}>
                {SHARE.format((pointed.value / all) * 100)}
              </span>{" "}
              % of this window
            </>
          )}
        </p>
      </header>

      <div className="relative min-h-0 flex-1 overflow-y-auto px-6 pb-3">
        {shown && all === 0 && (
          <p className="text-[13px] text-zinc-500">
            Nothing was sampled in this stretch of time.
          </p>
        )}
        <div className="relative" style={{ height: rows * ROW }}>
          {blocks.map((block) => (
            <button
              key={block.id}
              type="button"
              data-testid="flame-block"
              data-name={block.name}
              data-depth={block.depth}
              data-samples={block.value}
              aria-label={`${block.name}, ${COUNT.format(block.value)} samples`}
              onMouseEnter={() => setPointed(block)}
              onMouseLeave={() =>
                setPointed((now) => (now?.id === block.id ? null : now))
              }
              onFocus={() => setPointed(block)}
              onClick={() => setZoom([...(focused?.path ?? []), ...block.path])}
              className={`absolute truncate rounded-[3px] px-1.5 text-left text-[11px] leading-5 text-zinc-800 hover:brightness-95 ${NUMBER} ${FOCUS}`}
              style={{
                top: block.depth * ROW,
                left: `calc(${block.x0 * 100}% + 1px)`,
                width: `calc(${(block.x1 - block.x0) * 100}% - 2px)`,
                height: ROW - 2,
                backgroundColor: colourOf(block),
              }}
            >
              {block.name}
            </button>
          ))}
        </div>
      </div>
    </section>
  );
}
