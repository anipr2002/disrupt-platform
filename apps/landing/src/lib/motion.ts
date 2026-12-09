"use client";

import {
  createContext,
  type RefObject,
  useContext,
  useEffect,
  useRef,
  useState,
} from "react";
import { shownStep, stepAt } from "./loop";

/**
 * Whether the drawings inside are playing. A row of cards plays only the one in the
 * middle; the others hold still on the frame that shows the most, so one thing moves
 * at a time. Outside a row, everything plays.
 */
export const Playing = createContext(true);

/** Whether the person asked for less motion; false until the page knows. */
export function useReducedMotion(): boolean {
  const [reduced, setReduced] = useState(false);
  useEffect(() => {
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setReduced(query.matches);
    update();
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  return reduced;
}

/**
 * Whether `ref` is on screen, or near it. With `once`, it stays true after the first
 * time, for things that rise into place and stay.
 */
export function useInView(
  ref: RefObject<Element | null>,
  { once = false, margin = "120px" }: { once?: boolean; margin?: string } = {},
): boolean {
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (!entry) return;
        if (once) {
          if (entry.isIntersecting) {
            setSeen(true);
            observer.disconnect();
          }
        } else {
          setSeen(entry.isIntersecting);
        }
      },
      { rootMargin: margin },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [ref, once, margin]);
  return seen;
}

/**
 * Calls `draw` with the seconds since the page opened on every frame while `ref` is on
 * screen, and once, still, for someone who asked for less motion. The drawing changes
 * the elements itself, so a frame never re-renders React.
 */
export function useFrame(
  ref: RefObject<Element | null>,
  draw: (seconds: number) => void,
): void {
  const visible = useInView(ref);
  const reduced = useReducedMotion();
  const playing = useContext(Playing);
  const latest = useRef(draw);
  latest.current = draw;
  useEffect(() => {
    if (reduced || !playing) {
      latest.current(12);
      return;
    }
    if (!visible) return;
    let frame = 0;
    const tick = (now: number) => {
      latest.current(now / 1000);
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [visible, reduced, playing]);
}

/**
 * The step of a card's scene: each held for its time, round again, counted only while
 * the card is on screen. It starts from the first step each time the card begins to
 * play. A card that is not playing, or someone who asked for less motion, sees
 * `still`, the step that shows the most.
 */
export function useScene(
  ref: RefObject<Element | null>,
  durations: readonly number[],
  still = durations.length - 1,
): number {
  const visible = useInView(ref);
  const reduced = useReducedMotion();
  const playing = useContext(Playing);
  const [step, setStep] = useState(0);
  const elapsed = useRef(0);
  const key = durations.join(",");
  useEffect(() => {
    if (!playing) {
      elapsed.current = 0;
      setStep(0);
    }
  }, [playing]);
  useEffect(() => {
    if (reduced || !visible || !playing) return;
    const times = key.split(",").map(Number);
    let last = performance.now();
    const timer = window.setInterval(() => {
      const now = performance.now();
      elapsed.current += now - last;
      last = now;
      setStep(stepAt(elapsed.current, times));
    }, 80);
    return () => window.clearInterval(timer);
  }, [visible, reduced, playing, key]);
  return shownStep({ step, still, playing, reduced });
}
