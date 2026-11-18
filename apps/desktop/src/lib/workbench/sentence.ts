/**
 * A message as the screens show it: what the engine or viam-server said, which comes
 * in lowercase with no full stop, set as a sentence.
 */

/** `message` with a capital first letter and a full stop, unless it has one. */
export function sentence(message: string): string {
  const words = message.trim();
  if (words === "") return words;
  const capital = words.charAt(0).toUpperCase() + words.slice(1);
  return /[.!?]$/.test(capital) ? capital : `${capital}.`;
}

/** What went wrong in a call, as a sentence. */
export function errorSentence(error: unknown): string {
  return sentence(error instanceof Error ? error.message : String(error));
}
