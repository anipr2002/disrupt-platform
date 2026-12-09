"use client";

import { useContext } from "react";
import { Playing } from "~/lib/motion";

/**
 * The pointer a card shows doing what its caption says, as a translucent dot like the
 * app's own recordings of itself. It glides to each place and gives when it presses.
 */
export function Cursor({
  x,
  y,
  pressed = false,
  hidden = false,
  ink = "light",
}: {
  x: number;
  y: number;
  pressed?: boolean;
  hidden?: boolean;
  /** "dark" over the app's white page, where the light dot would not show. */
  ink?: "light" | "dark";
}) {
  // A card at the side holds still, and shows no hand at work on it.
  const playing = useContext(Playing);
  return (
    <span
      aria-hidden="true"
      className="fake-cursor"
      data-pressed={pressed}
      data-ink={ink}
      style={{
        translate: `${x}px ${y}px`,
        opacity: hidden || !playing ? 0 : 1,
      }}
    />
  );
}
