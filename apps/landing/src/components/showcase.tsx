"use client";

import { clsx } from "clsx";
import {
  type KeyboardEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { Playing, useInView } from "~/lib/motion";
import { COPIES, cardAlong, itemOf, nearestCard, recentred } from "~/lib/track";
import { Fit } from "./fit";

export interface ShowcaseItem {
  /** The caption's first words, in the page's dark text: what this is. */
  title: string;
  /** The rest of the caption, muted: what it does for you. */
  body: string;
  /** The picture: the app drawn at 560 × 560 on its dark surface, scaled to fit. */
  visual: ReactNode;
}

/**
 * A section as enclose.dev lays its own out: a heading of two sentences, the second
 * muted, over a row of cards, each a drawing of the app, that scrolls sideways and
 * snaps each card to the middle, and goes round for ever (`lib/track.ts` says how).
 * Only the card in the middle plays. A click on a card beside the middle one brings it
 * there; with the row focused, the arrow keys do the same.
 */
export function Showcase({
  id,
  lead,
  rest,
  note,
  items,
  start = 1,
}: {
  id: string;
  lead: string;
  rest: ReactNode;
  note?: ReactNode;
  items: ShowcaseItem[];
  /** The card in the middle when the page opens, so both sides show a neighbour. */
  start?: number;
}) {
  const section = useRef<HTMLElement>(null);
  const track = useRef<HTMLUListElement>(null);
  const seen = useInView(section, { once: true, margin: "-120px" });
  const count = items.length;
  // The slot in the middle of the row, counted across every copy of the cards.
  const [current, setCurrent] = useState(recentred(start, count));
  const slots = Array.from({ length: COPIES * count }, (_, slot) => slot);

  const centres = useCallback(() => {
    const row = track.current;
    if (!row) return [];
    return Array.from(row.children, (child) => {
      const card = child as HTMLElement;
      return card.offsetLeft + card.offsetWidth / 2;
    });
  }, []);

  const bring = useCallback(
    (index: number, smooth: boolean) => {
      const row = track.current;
      const centre = centres()[index];
      if (!row || centre === undefined) return;
      const reduced = window.matchMedia(
        "(prefers-reduced-motion: reduce)",
      ).matches;
      row.scrollTo({
        left: centre - row.clientWidth / 2,
        behavior: smooth && !reduced ? "smooth" : "instant",
      });
    },
    [centres],
  );

  useEffect(() => {
    bring(recentred(start, count), false);
    const row = track.current;
    if (!row) return;
    let frame = 0;
    let rest = 0;
    const middle = () =>
      nearestCard(centres(), row.scrollLeft + row.clientWidth / 2);
    // Once the row is at rest in an outer copy, the same card in the middle copy takes
    // its place: the row moves by whole copies, which shows exactly what it showed.
    const settle = () => {
      const all = centres();
      const slot = middle();
      const target = recentred(slot, count);
      const from = all[slot];
      const to = all[target];
      if (target === slot || from === undefined || to === undefined) return;
      row.scrollLeft += to - from;
      setCurrent(target);
    };
    // Where the browser says when scrolling ends, that; elsewhere, a pause in it.
    const ends = "onscrollend" in window;
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => setCurrent(middle()));
      if (!ends) {
        window.clearTimeout(rest);
        rest = window.setTimeout(settle, 160);
      }
    };
    row.addEventListener("scroll", onScroll, { passive: true });
    if (ends) row.addEventListener("scrollend", settle);
    return () => {
      row.removeEventListener("scroll", onScroll);
      row.removeEventListener("scrollend", settle);
      cancelAnimationFrame(frame);
      window.clearTimeout(rest);
    };
  }, [bring, centres, start, count]);

  const onKey = (event: KeyboardEvent<HTMLUListElement>) => {
    const step =
      event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (!step) return;
    event.preventDefault();
    // Moved from the keyboard, so it moves at once.
    bring(cardAlong(current, step, slots.length), false);
  };

  return (
    <section
      ref={section}
      id={id}
      aria-labelledby={`${id}-heading`}
      data-seen={seen || undefined}
      className="pt-44 md:pt-60"
    >
      <header className="mx-auto max-w-[880px] px-[var(--edge)] text-center">
        <h2
          id={`${id}-heading`}
          className="text-[clamp(2.125rem,1.7rem+1.7vw,3.25rem)] leading-[1.05] font-medium tracking-[-0.03em]"
        >
          <span className="rise block">{lead}</span>
          <span
            className="rise block text-[var(--muted)]"
            style={{ "--i": 1 } as React.CSSProperties}
          >
            {rest}
          </span>
        </h2>
        {note && (
          <p
            className="rise mt-5 flex items-center justify-center gap-1.5 text-sm text-[var(--muted)]"
            style={{ "--i": 2 } as React.CSSProperties}
          >
            {note}
          </p>
        )}
      </header>
      <ul
        ref={track}
        // biome-ignore lint/a11y/noNoninteractiveTabindex: the row scrolls, and the arrow keys move it a card at a time
        tabIndex={0}
        aria-label={lead}
        onKeyDown={onKey}
        className="track mt-16 pb-1 outline-none focus-visible:[&>li[data-current]_.card]:shadow-[0_0_0_2px_var(--bg),0_0_0_4px_var(--indigo)] md:mt-20"
      >
        {slots.map((slot) => {
          const index = itemOf(slot, count);
          const item = items[index];
          if (!item) return null;
          // Only the middle copy is read out; the others are there to scroll into.
          const copy = slot !== recentred(slot, count);
          return (
            // The arrow keys on the row do from the keyboard what a click on a card does.
            <li
              key={`${slot}-${item.title}`}
              data-current={slot === current || undefined}
              aria-hidden={copy || undefined}
              aria-roledescription="slide"
              aria-label={`${index + 1} of ${count}: ${item.title}`}
              onClick={slot === current ? undefined : () => bring(slot, true)}
              className={clsx(slot !== current && "cursor-pointer")}
            >
              <div className="card overflow-hidden rounded-[clamp(14px,2.6vw,22px)] shadow-[0_0_0_1px_rgb(0_0_0/0.08),0_1px_2px_rgb(0_0_0/0.06),0_32px_64px_-32px_rgb(30_27_75/0.55)] transition-shadow duration-200">
                <Fit width={560} height={560} stageClassName="stage">
                  <Playing value={slot === current}>{item.visual}</Playing>
                </Fit>
              </div>
              <p className="mx-1 mt-[18px] max-w-[50ch] text-[clamp(1rem,0.95rem+0.19vw,1.125rem)] leading-[1.3] text-[var(--muted)]">
                <strong className="font-medium text-[var(--fg)]">
                  {item.title}
                </strong>{" "}
                {item.body}
              </p>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
