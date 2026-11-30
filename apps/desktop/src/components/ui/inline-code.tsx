import { Fragment } from "react";
import { NUMBER } from "./styles";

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

/** The look of a name in a message: mono on a quiet chip, never breaking mid-name. */
export const INLINE_CODE = `rounded-[5px] bg-zinc-100 px-1 py-px text-[0.92em] text-zinc-800 [overflow-wrap:anywhere] ${NUMBER}`;

/**
 * A message with its backticked names set as code: topics, nodes, parameters and
 * commands a person may copy or type, in Geist Mono on a zinc chip, and the words
 * around them as they are. Use it wherever a message from the engine is shown.
 */
export function InlineCode({ children }: { children: string }) {
  return codePieces(children).map((piece, index) =>
    piece.code ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: the pieces of one message never move
      <code key={index} className={INLINE_CODE}>
        {piece.text}
      </code>
    ) : (
      // biome-ignore lint/suspicious/noArrayIndexKey: as above
      <Fragment key={index}>{piece.text}</Fragment>
    ),
  );
}
