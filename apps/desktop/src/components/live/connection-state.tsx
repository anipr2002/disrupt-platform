"use client";

import { useEffect, useState } from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import type { SourceKind } from "@/lib/live/bridge";
import {
  agoText,
  type Connection,
  serverName,
  tryingText,
} from "@/lib/live/connection";
import { clockText } from "@/lib/live/topics";
import { FOCUS, NUMBER, PILL_BUTTON } from "../ui/styles";

const utcOffsetMinutes = () => -new Date().getTimezoneOffset();

/** Text with its numbers in Geist Mono and its words left in Inter. */
function Figures({ children }: { children: string }) {
  return children.split(/(\d[\d.,:]*)/).map((part, index) =>
    /^\d/.test(part) ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one line never move
      <span key={index} className={NUMBER}>
        {part}
      </span>
    ) : (
      part
    ),
  );
}

/** The time now in nanoseconds since 1970, again every `everyMs` while shown. */
export function useNowNs(everyMs: number): bigint {
  const [now, setNow] = useState(() => BigInt(Date.now()) * 1_000_000n);
  useEffect(() => {
    const tick = () => setNow(BigInt(Date.now()) * 1_000_000n);
    tick();
    const timer = setInterval(tick, everyMs);
    return () => clearInterval(timer);
  }, [everyMs]);
  return now;
}

/**
 * In place of the dashboard while a live source has never answered: whom it is
 * reaching, why it has not answered in plain words, that it is still trying, and the
 * address to correct where it is shown. Nothing on it looks live, and there is no Stop,
 * since nothing was ever sent there.
 */
export function Unreached({
  connection,
  kind,
  onConnect,
  onCancel,
}: {
  connection: Extract<Connection, { at: "reaching" | "unreached" }>;
  kind: SourceKind | null;
  /** Reaches for the address typed, or the same one again at once. */
  onConnect: (address: string) => void;
  onCancel: () => void;
}) {
  const now = useNowNs(250);
  const [address, setAddress] = useState(connection.address);
  const changed = address.trim() !== connection.address;

  if (connection.at === "reaching")
    return (
      <div
        data-testid="source-reaching"
        className="grid flex-1 place-items-center px-6"
      >
        <p className="text-[13px] text-zinc-500">
          Reaching <span className="text-zinc-900">{connection.address}</span>…
        </p>
      </div>
    );

  return (
    <div
      data-testid="source-unreached"
      className="grid flex-1 place-items-center overflow-y-auto px-6 py-10"
    >
      <div className="flex w-full max-w-md flex-col gap-1.5">
        <h2 className="text-[15px] font-semibold tracking-tighter text-balance text-zinc-900">
          Nothing answers at {connection.address}
        </h2>
        {connection.cause && (
          <p
            data-testid="source-cause"
            className="text-[13px] text-pretty text-zinc-600"
          >
            {connection.cause}
          </p>
        )}
        <p data-testid="source-trying" className="text-[12px] text-zinc-400">
          <Figures>{tryingText(connection, now)}</Figures>
        </p>
        <form
          className="mt-4 flex items-center gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            onConnect(address.trim() || connection.address);
          }}
        >
          <input
            aria-label={`Address of ${serverName(kind)}`}
            data-testid="source-address"
            value={address}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            onChange={(event) => setAddress(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape" && changed) {
                event.preventDefault();
                setAddress(connection.address);
              }
            }}
            className={`h-8 min-w-0 flex-1 rounded-full bg-zinc-100 px-3 text-[13px] text-zinc-900 ${NUMBER} ${FOCUS}`}
          />
          <button
            tabIndex={0}
            type="submit"
            data-testid="source-retry"
            className={`${PILL_BUTTON} min-w-[5.5rem] justify-center bg-zinc-900 px-3 font-medium text-white hover:bg-zinc-700`}
          >
            <MorphLabel>{changed ? "Connect" : "Try now"}</MorphLabel>
          </button>
          <button
            tabIndex={0}
            type="button"
            data-testid="source-cancel"
            onClick={onCancel}
            className={`${PILL_BUTTON} px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900`}
          >
            Cancel
          </button>
        </form>
        {connection.raw && connection.raw !== connection.cause && (
          <details className="mt-3 text-[12px] text-zinc-400">
            <summary
              className={`w-fit cursor-default rounded select-none hover:text-zinc-700 ${FOCUS}`}
            >
              What the connection said
            </summary>
            <p className={`mt-1.5 text-pretty break-words ${NUMBER}`}>
              {connection.raw}
            </p>
          </details>
        )}
      </div>
    </div>
  );
}

/**
 * Over the top of the dashboard while a source that answered before is lost: when it
 * went, how long ago, that it is being reached again, and a way to stop trying. It
 * covers the panels rather than pushing them down, so nothing moves when it comes and
 * goes. Stop stays where it always is, in the bar above.
 */
export function LostBand({
  connection,
  onStopTrying,
}: {
  connection: Extract<Connection, { at: "lost" }>;
  onStopTrying: () => void;
}) {
  const now = useNowNs(100);
  const since = connection.sinceNs;
  return (
    <output
      data-testid="source-lost"
      className="absolute inset-x-0 top-0 z-30 flex h-9 items-center gap-3 border-b border-zinc-200 bg-white/95 px-4 text-[13px] shadow-[0_1px_2px_rgb(0_0_0/0.04)] backdrop-blur-sm"
    >
      <span
        aria-hidden
        className="size-1.5 shrink-0 rounded-full bg-zinc-400"
      />
      <span className="shrink-0 font-medium text-zinc-900">
        Lost {connection.address}
      </span>
      {since !== null && (
        <span className="shrink-0 text-zinc-500">
          at{" "}
          <span className={`text-zinc-900 ${NUMBER}`}>
            {clockText(since, utcOffsetMinutes())}
          </span>
          <span className="inline-block w-[11ch] pl-1.5">
            <Figures>{agoText(since, now)}</Figures>
          </span>
        </span>
      )}
      <span
        data-testid="source-trying"
        title={connection.raw ?? undefined}
        className="min-w-0 truncate text-zinc-500"
      >
        <Figures>{tryingText(connection, now)}</Figures>
        {connection.cause && (
          <span className="text-zinc-400"> · {connection.cause}</span>
        )}
      </span>
      <button
        tabIndex={0}
        type="button"
        data-testid="source-stop-trying"
        onClick={onStopTrying}
        className={`${PILL_BUTTON} ml-auto px-2.5 text-zinc-600 hover:bg-zinc-100 hover:text-zinc-900`}
      >
        Stop trying
      </button>
    </output>
  );
}
