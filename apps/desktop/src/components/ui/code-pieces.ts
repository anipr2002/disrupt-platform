/**
 * Messages cut where they quote names in backticks, for `InlineCode`
 * (`inline-code.tsx`). Kept free of React so the rule can be tested.
 */

/** One piece of a message: words, or a name to type exactly. */
export interface CodePiece {
  code: boolean;
  text: string;
}

/**
 * A message cut where it quotes names in backticks, as the engine writes them
 * (`` `foxglove_bridge` keeps 1 ``). A lone backtick, with no partner, stays as it is.
 */
export function codePieces(message: string): CodePiece[] {
  const pieces: CodePiece[] = [];
  let rest = message;
  for (;;) {
    const open = rest.indexOf("`");
    const close = open === -1 ? -1 : rest.indexOf("`", open + 1);
    if (close === -1) break;
    if (open > 0) pieces.push({ code: false, text: rest.slice(0, open) });
    if (close > open + 1)
      pieces.push({ code: true, text: rest.slice(open + 1, close) });
    rest = rest.slice(close + 1);
  }
  if (rest) pieces.push({ code: false, text: rest });
  return pieces;
}
