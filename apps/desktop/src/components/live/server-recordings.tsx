"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import {
  DEFAULT_SERVER,
  listingCount,
  normaliseServer,
  type PlatformListing,
  SERVER_KEY,
  serverRows,
} from "@/lib/live/platform";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import { FOCUS, NUMBER, PRESS } from "../ui/styles";

const FIELD = `h-8 min-w-0 flex-1 rounded-full bg-zinc-100 px-3.5 text-zinc-900 placeholder:text-zinc-400 ${FOCUS} data-quiet:focus-visible:ring-0`;
const PRIMARY = `h-8 shrink-0 rounded-full bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 disabled:opacity-60 ${PRESS} ${FOCUS}`;

/** The device filter's value for every device; IDs start `dev_`, so it is never one. */
const EVERY_DEVICE = "*";

const said = (error: unknown) =>
  error instanceof Error ? error.message : String(error);

function keptServer(): string {
  try {
    return localStorage.getItem(SERVER_KEY) ?? DEFAULT_SERVER;
  } catch {
    return DEFAULT_SERVER;
  }
}

/**
 * Recordings a data platform server keeps, by its address: listed newest first, by
 * device when one is chosen, and opened with a click, read from the server by range as
 * any recording at a URL is. The engine reaches the server, not this window. Until
 * sign-in exists a server answers only programs on its own computer, which the line
 * above it says (`RecordingForm`).
 */
export function ServerRecordings({
  list,
  open,
  closes,
  autoFocus = true,
}: {
  /** The server's recordings, newest first, and its devices; only a device's if given. */
  list: (server: string, deviceId: string | null) => Promise<PlatformListing>;
  /** Opens one; resolves once the engine has read its index. */
  open: (server: string, recording: string) => Promise<void>;
  /** The source open now, which opening one closes. */
  closes: string | null;
  autoFocus?: boolean;
}) {
  const [address, setAddress] = useState(keptServer);
  const [listing, setListing] = useState<PlatformListing | null>(null);
  const [device, setDevice] = useState(EVERY_DEVICE);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [opening, setOpening] = useState<string | null>(null);
  const field = useRef<HTMLInputElement>(null);
  // Answers to an older question are dropped when a newer one is asked.
  const asked = useRef(0);

  const ask = (text: string, deviceId: string) => {
    const server = normaliseServer(text);
    if (server === null) {
      setProblem(`Give a server's address, such as ${DEFAULT_SERVER}`);
      return;
    }
    const question = ++asked.current;
    setBusy(true);
    list(server, deviceId === EVERY_DEVICE ? null : deviceId)
      .then((answer) => {
        if (question !== asked.current) return;
        setListing(answer);
        setProblem(null);
        try {
          localStorage.setItem(SERVER_KEY, answer.server || server);
        } catch {
          // Not kept; the default is offered next time.
        }
      })
      .catch((error: unknown) => {
        if (question !== asked.current) return;
        setListing(null);
        setProblem(said(error));
      })
      .finally(() => {
        if (question === asked.current) setBusy(false);
      });
  };

  // The server listed last is listed again as this shows.
  // biome-ignore lint/correctness/useExhaustiveDependencies: once, as it shows
  useEffect(() => ask(address, EVERY_DEVICE), []);

  const rows = listing ? serverRows(listing) : [];
  const devices = listing?.devices ?? [];
  const items = [
    { value: EVERY_DEVICE, label: "Every device" },
    ...devices.map((d) => ({ value: d.id, label: d.name })),
  ];

  return (
    <div>
      <form
        aria-label="List a server's recordings"
        className="flex items-start gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          ask(address, device);
        }}
      >
        <input
          ref={field}
          data-address
          data-testid="server-address"
          aria-label="Server address"
          value={address}
          // biome-ignore lint/a11y/noAutofocus: chosen to type an address
          autoFocus={autoFocus}
          onFocus={(event) => event.target.select()}
          onChange={(event) => setAddress(event.target.value)}
          autoComplete="off"
          spellCheck={false}
          placeholder={DEFAULT_SERVER}
          className={FIELD}
        />
        <button
          type="submit"
          data-testid="server-list"
          disabled={busy}
          className={PRIMARY}
        >
          List
        </button>
      </form>
      {closes && (
        <p data-testid="source-closes" className="mt-2 truncate text-zinc-500">
          Opening one closes <span className="text-zinc-700">{closes}</span>.
        </p>
      )}
      {problem && (
        <p
          role="alert"
          data-testid="server-problem"
          className="mt-2 text-xs break-words text-red-600"
        >
          {problem}
        </p>
      )}
      {listing && (
        <div className="mt-4" data-testid="server-recordings">
          <div className="flex h-7 items-center justify-between gap-3">
            <span
              data-testid="server-count"
              className={clsx("text-xs text-zinc-500", busy && "opacity-60")}
            >
              {listingCount(listing)}
            </span>
            {devices.length > 1 && (
              <Select
                value={device}
                items={items}
                onValueChange={(next) => {
                  if (next === null) return;
                  setDevice(next);
                  ask(listing.server || address, next);
                }}
              >
                <SelectTrigger
                  variant="pill"
                  aria-label="Device"
                  data-testid="server-device"
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {items.map((item) => (
                    <SelectItem key={item.value} value={item.value}>
                      {item.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          </div>
          <ul
            aria-label="Recordings on the server"
            className="-mx-2 mt-1 flex flex-col gap-px"
          >
            {rows.map((row) => (
              <li key={row.id} data-testid="server-row" data-id={row.id}>
                <button
                  type="button"
                  data-recent
                  disabled={opening !== null}
                  title={row.path}
                  onClick={() => {
                    setOpening(row.id);
                    setProblem(null);
                    open(listing.server || address, row.id)
                      .catch((error: unknown) => setProblem(said(error)))
                      .finally(() => setOpening(null));
                  }}
                  className={`grid w-full gap-0.5 rounded-xl px-2 py-2 text-left hover:bg-zinc-50 focus-visible:bg-zinc-50 disabled:hover:bg-transparent ${FOCUS}`}
                >
                  <span className="flex min-w-0 items-center gap-3">
                    <span className="truncate font-medium">{row.title}</span>
                    <span
                      className={clsx(
                        "ml-auto shrink-0 text-xs",
                        opening === row.id
                          ? "text-indigo-600"
                          : `text-zinc-500 ${NUMBER}`,
                      )}
                    >
                      {opening === row.id ? "Opening" : row.when}
                    </span>
                  </span>
                  <span className="truncate text-xs text-zinc-500">
                    {row.detail}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
