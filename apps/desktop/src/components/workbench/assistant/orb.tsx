"use client";

import { type OrbState, ThinkingOrb } from "thinking-orbs";

/**
 * The assistant's orb at the size of a line of text (Libraries.dev's thinking orbs),
 * saying what kind of work it is at: thinking, looking something up, arranging. The
 * words beside it always say the same, so it is hidden from screen readers; for
 * someone who asks for less motion the library draws one still frame.
 */
export function Orb({ state }: { state: OrbState }) {
  return (
    <span
      aria-hidden
      className="-my-0.5 grid size-4 shrink-0 place-items-center"
    >
      <ThinkingOrb
        state={state}
        size={20}
        theme="light"
        aria-hidden
        data-testid="assistant-orb"
        data-orb={state}
      />
    </span>
  );
}
