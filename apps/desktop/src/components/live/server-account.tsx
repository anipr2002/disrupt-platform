"use client";

import {
  codeText,
  holderText,
  type PlatformStanding,
  pageText,
} from "@/lib/live/platform";
import { PILL_BUTTON } from "../ui/styles";

const DARK = `${PILL_BUTTON} bg-zinc-900 px-3 font-medium text-white hover:bg-zinc-700 disabled:opacity-60`;
const QUIET = `${PILL_BUTTON} px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 disabled:opacity-60`;

/**
 * Who the app is signed in to a server as, and the way to sign in or out: a code to
 * type on the server's sign-in page, which the engine waits on. The engine keeps the
 * session; this shows only who it is. Nothing shows for a server without sign-in.
 */
export function ServerAccount({
  standing,
  busy,
  onSignIn,
  onSignOut,
  onOpenPage,
}: {
  standing: PlatformStanding;
  /** A request is under way, so the buttons wait. */
  busy: boolean;
  onSignIn: () => void;
  /** Signs out, or stops waiting for the code. */
  onSignOut: () => void;
  onOpenPage: () => void;
}) {
  if (standing.state === "open") return null;
  return (
    <div
      data-testid="server-account"
      data-state={standing.state}
      className="mt-3"
    >
      {standing.state === "signed_out" && (
        <div className="flex min-h-7 items-center justify-between gap-3">
          <span className="text-pretty text-zinc-500">
            {standing.problem
              ? `Not signed in: ${standing.problem}.`
              : "This server wants a sign-in to show its recordings."}
          </span>
          <button
            type="button"
            data-testid="server-sign-in"
            disabled={busy}
            onClick={onSignIn}
            className={DARK}
          >
            Sign in
          </button>
        </div>
      )}
      {standing.state === "waiting" && (
        <div className="grid gap-2">
          <span className="text-zinc-500">
            Type this code on{" "}
            <span
              data-testid="server-page"
              className="text-zinc-900 select-all"
              title={standing.page}
            >
              {pageText(standing.page)}
            </span>
            , and sign in there.
          </span>
          <div className="flex items-center justify-between gap-3">
            <span
              data-testid="server-code"
              className="font-mono text-lg tracking-widest text-zinc-900 select-all"
            >
              {codeText(standing.code)}
            </span>
            <span className="flex items-center gap-1">
              <button
                type="button"
                data-testid="server-cancel"
                disabled={busy}
                onClick={onSignOut}
                className={QUIET}
              >
                Cancel
              </button>
              <button
                type="button"
                data-testid="server-open-page"
                disabled={busy}
                onClick={onOpenPage}
                className={DARK}
              >
                Open page
              </button>
            </span>
          </div>
        </div>
      )}
      {standing.state === "signed_in" && (
        <div className="grid gap-1">
          <div className="flex min-h-7 items-center justify-between gap-3">
            <span
              data-testid="server-holder"
              className="truncate text-zinc-500"
            >
              Signed in as{" "}
              <span className="text-zinc-900">{holderText(standing)}</span>
              {" · "}
              {standing.role}
            </span>
            <button
              type="button"
              data-testid="server-sign-out"
              disabled={busy}
              onClick={onSignOut}
              className={QUIET}
            >
              Sign out
            </button>
          </div>
          {standing.problem && (
            <span className="text-xs text-pretty text-zinc-500">
              {standing.problem}
            </span>
          )}
        </div>
      )}
    </div>
  );
}
