"use client";

import { useEffect, useRef, useState } from "react";
import { TextMorph } from "torph";
import { lastInput, watchInput } from "@/lib/last-input";

/**
 * How a label morphs: Lochie Axon's torph, at the house's strong ease-out and under
 * the 200 ms every motion here stays within. torph itself shows the new text at once
 * for someone who asks for less motion.
 */
export const MORPH = {
  duration: 180,
  ease: "cubic-bezier(0.23, 1, 0.32, 1)",
  respectReducedMotion: true,
} as const;

function morphOn(element: HTMLElement, text: string): TextMorph {
  const morph = new TextMorph({ element, ...MORPH });
  // A new morph's first text is placed, not animated.
  morph.update(text);
  return morph;
}

/**
 * A button's label that changes with its state ("Save" to "Saving", "Pin" to
 * "Pinned"), morphing letter by letter when the change follows a click and changing at
 * once when it follows a key press, as nothing here animates in response to a key.
 *
 * torph owns the span's contents once mounted, so React renders only the first text
 * and every later one goes through torph. Screen readers get the whole label from
 * torph's own hidden copy, not the letters it animates.
 */
export function MorphLabel({
  children,
  className,
}: {
  children: string;
  className?: string;
}) {
  const element = useRef<HTMLSpanElement>(null);
  const morph = useRef<TextMorph | null>(null);
  const [first] = useState(children);
  const latest = useRef(children);
  latest.current = children;

  useEffect(() => {
    const node = element.current;
    if (!node) return;
    const unwatch = watchInput(window);
    morph.current = morphOn(node, latest.current);
    return () => {
      morph.current?.destroy();
      morph.current = null;
      unwatch();
    };
  }, []);

  useEffect(() => {
    const node = element.current;
    const current = morph.current;
    if (!node || !current) return;
    if (lastInput() === "keyboard") {
      // torph animates every change it is given, so a change it must not animate
      // starts a morph afresh on the new text.
      current.destroy();
      node.textContent = children;
      morph.current = morphOn(node, children);
    } else {
      current.update(children);
    }
  }, [children]);

  return (
    <span ref={element} className={className}>
      {first}
    </span>
  );
}
