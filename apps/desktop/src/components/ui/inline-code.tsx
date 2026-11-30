import { Fragment } from "react";
import { codePieces } from "./code-pieces";
import { NUMBER } from "./styles";

export { type CodePiece, codePieces } from "./code-pieces";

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
