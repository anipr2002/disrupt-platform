/**
 * Reads a machine's address and API key out of text pasted from the Viam app's
 * CONNECT tab (the Python, TypeScript and Go snippets), the viam CLI, or lines
 * labelled "API key ID" and "API key". Pasting that whole block is easier than
 * copying three values one at a time, and a key's two halves are easy to swap.
 */

import type { ApiKey } from "@/lib/datalink/client";

export interface ConnectCode {
  /** The machine's host, as written in the code; null when the code names none. */
  address: string | null;
  /** The API key, only when both its id and the key itself are there. */
  key: ApiKey | null;
}

// Anything between a Go call's opening bracket and its next argument: spaces and comments.
const GAP = String.raw`(?:\s|/\*[\s\S]*?\*/|//[^\n]*\n)*`;

const ADDRESS = [
  /\bat_address\(\s*['"]([^'"]+)['"]/,
  /\bhost\s*[:=]\s*['"]([^'"]+)['"]/,
  new RegExp(String.raw`\bclient\.New\(${GAP}[^,]*,${GAP}"([^"]+)"`),
];

const KEY_ID = [
  /\bapi_key_id\s*=\s*['"]([^'"]+)['"]/,
  /\bauthEntity\s*:\s*['"]([^'"]+)['"]/,
  new RegExp(String.raw`\bWithEntityCredentials\(${GAP}"([^"]+)"`),
  /--key-id[=\s]+(\S+)/,
  /^\s*(?:API\s+)?key\s+ID\s*:\s*(\S+)/im,
];

const KEY = [
  /\bapi_key\s*=\s*['"]([^'"]+)['"]/,
  /\bpayload\s*:\s*['"]([^'"]+)['"]/i,
  /--key(?!-)[=\s]+(\S+)/,
  /^\s*(?:API\s+key|Key\s+value)\s*:\s*(\S+)/im,
];

/** The first match of `patterns` in `text`: undefined if none matched, null if only a placeholder did. */
function find(text: string, patterns: RegExp[]): string | null | undefined {
  for (const pattern of patterns) {
    const value = pattern.exec(text)?.[1];
    if (value !== undefined) {
      // The app shows "<API-KEY>" and the like until "Include API key" is turned on.
      return value.startsWith("<") ? null : value;
    }
  }
  return undefined;
}

/**
 * What `text` says about connecting, or null when it is not connect code at all, such
 * as a plain address typed by hand.
 */
export function readConnectCode(text: string): ConnectCode | null {
  const address = find(text, ADDRESS);
  const id = find(text, KEY_ID);
  const key = find(text, KEY);
  if (address === undefined && id === undefined && key === undefined) {
    return null;
  }
  return {
    address: address ?? null,
    key: id && key ? { id, key } : null,
  };
}
