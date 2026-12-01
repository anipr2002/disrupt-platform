"use client";

import { clsx } from "clsx";
import {
  type ClipboardEvent,
  type ElementType,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
  useState,
} from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import type { ApiKey, MachineStatus } from "@/lib/datalink/client";
import { readConnectCode } from "@/lib/workbench/connect-code";
import { isConfigPath, keyProblemWords } from "@/lib/workbench/machine";
import { KeyIcon } from "../icons/bulk/key";
import { XIcon } from "../icons/bulk/x";
import { FOCUS, PRESS } from "../ui/styles";

/**
 * The pieces for reaching a machine, shared by the home screen and the machine
 * popover: the field for an address or a configuration file, and the fields for an
 * API key when a machine asks for one.
 */

export const FIELD =
  "h-8 min-w-0 flex-1 rounded-lg bg-zinc-100 px-2.5 text-[13px] text-zinc-900 outline-none placeholder:text-zinc-400 focus-visible:ring-2 focus-visible:ring-indigo-300";

export const PRIMARY = `h-8 shrink-0 rounded-full bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 ${PRESS} ${FOCUS}`;

export const SECONDARY = `h-8 rounded-full bg-zinc-100 px-3.5 text-zinc-700 hover:bg-zinc-200 ${PRESS} ${FOCUS}`;

/**
 * Moves the keyboard between the address field and the machines listed below it.
 * Put on an element marked `data-connect-view` that holds both; the field is marked
 * `data-address` and each machine `data-recent`.
 */
export function moveThroughRecent(event: KeyboardEvent<HTMLElement>) {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const view = event.currentTarget.closest("[data-connect-view]");
  if (!view) return;
  const stops = [
    ...view.querySelectorAll<HTMLElement>("[data-address], [data-recent]"),
  ];
  const at = stops.indexOf(document.activeElement as HTMLElement);
  const next = at + (event.key === "ArrowDown" ? 1 : -1);
  if (at === -1 || next < 0 || next >= stops.length) return;
  event.preventDefault();
  stops[next].focus();
}

/**
 * The field for a machine's address, code pasted from the Viam app, or a
 * configuration file for this app to run, with the button that goes there. A key that
 * came with pasted code is shown under it and given with the address.
 *
 * `address` is held outside, so whatever lists machines beside it can narrow to it.
 */
export function AddressForm({
  address,
  onAddress,
  onConnect,
  inputRef,
  autoFocus = false,
  className,
}: {
  address: string;
  onAddress: (address: string) => void;
  /** Resolves true once the machine was asked for, so the field can be cleared. */
  onConnect: (address: string, key?: ApiKey) => Promise<boolean>;
  inputRef?: Ref<HTMLInputElement>;
  autoFocus?: boolean;
  className?: string;
}) {
  // A key that came with code pasted from the Viam app, given with the address.
  const [codeKey, setCodeKey] = useState<ApiKey | null>(null);

  const takeCode = (text: string) => {
    const code = readConnectCode(text);
    if (!code) return false;
    if (code.address) onAddress(code.address);
    if (code.key) setCodeKey(code.key);
    return true;
  };

  return (
    <div className={className}>
      <form
        className="flex gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          void onConnect(address, codeKey ?? undefined).then((sent) => {
            if (sent) {
              onAddress("");
              setCodeKey(null);
            }
          });
        }}
      >
        <input
          ref={inputRef}
          data-address
          aria-label="Machine address"
          placeholder="Address, code from Viam, or config file"
          autoComplete="off"
          spellCheck={false}
          // biome-ignore lint/a11y/noAutofocus: the home screen is for reaching a machine, so typing starts here
          autoFocus={autoFocus}
          value={address}
          onPaste={(event: ClipboardEvent<HTMLInputElement>) => {
            if (takeCode(event.clipboardData.getData("text"))) {
              event.preventDefault();
            }
          }}
          onChange={(event) => {
            if (!takeCode(event.target.value)) onAddress(event.target.value);
          }}
          className={FIELD}
        />
        <button type="submit" className={PRIMARY}>
          <MorphLabel>{isConfigPath(address) ? "Run" : "Connect"}</MorphLabel>
        </button>
      </form>

      {codeKey && (
        <div className="mt-2 flex h-7 items-center gap-1.5 rounded-lg bg-indigo-50 pr-1 pl-2 text-indigo-900">
          <KeyIcon className="size-3.5 shrink-0 text-indigo-400" />
          <span className="min-w-0 truncate">
            With API key <span className="font-medium">{codeKey.id}</span>
          </span>
          <button
            type="button"
            aria-label="Leave the API key out"
            onClick={() => setCodeKey(null)}
            className={`ml-auto grid size-5 shrink-0 place-items-center rounded text-indigo-400 hover:bg-indigo-100 hover:text-indigo-700 ${PRESS} ${FOCUS}`}
          >
            <XIcon className="size-3" />
          </button>
        </div>
      )}
    </div>
  );
}

/**
 * The fields for an API key, when the machine being reached wants one or refused the
 * one given. The keyboard starts where typing is needed: at the key, once its id is
 * known.
 */
export function KeyForm({
  status,
  knownId,
  trying,
  onGiveKey,
  onCancel,
  firstRef,
  Title = "h2",
  showAddress = true,
}: {
  status: MachineStatus | null;
  /** The key id to fill in: the one presented now, or the one used last time. */
  knownId: string;
  /** Whether a key just given is being tried, so the button says so. */
  trying: boolean;
  onGiveKey: (key: ApiKey) => Promise<boolean>;
  onCancel: () => void;
  /** Takes whichever field the keyboard should start in. */
  firstRef?: Ref<HTMLInputElement>;
  /** What the machine's address is set in: a heading, or a popover's own title. */
  Title?: ElementType<{ className?: string; children?: ReactNode }>;
  /** Whether to name the machine above the fields, where nothing else does. */
  showAddress?: boolean;
}) {
  const [keyId, setKeyId] = useState(knownId);
  const [key, setKey] = useState("");
  const refused = status?.keyProblem === "refused";

  // Both halves pasted at once, from the Viam app or the CLI, fill both fields.
  const takeCode = (event: ClipboardEvent<HTMLInputElement>) => {
    const code = readConnectCode(event.clipboardData.getData("text"));
    if (!code?.key) return;
    event.preventDefault();
    setKeyId(code.key.id);
    setKey(code.key.key);
  };

  const startAtKey = keyId !== "";

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        // Cleared once sent, so a refused key's next try starts from an empty field.
        void onGiveKey({ id: keyId.trim(), key }).then((sent) => {
          if (sent) setKey("");
        });
      }}
    >
      {showAddress && (
        <Title className="truncate font-semibold tracking-tighter">
          {status?.address}
        </Title>
      )}
      <p
        data-testid="key-problem"
        className={clsx(
          showAddress && "mt-0.5",
          refused ? "text-red-600" : "text-zinc-500",
        )}
      >
        {keyProblemWords(status)}
      </p>
      <div className="mt-3 grid gap-2">
        <input
          ref={startAtKey ? undefined : firstRef}
          aria-label="API key ID"
          placeholder="API key ID"
          autoComplete="off"
          spellCheck={false}
          value={keyId}
          onPaste={takeCode}
          onChange={(event) => setKeyId(event.target.value)}
          className={FIELD}
        />
        <input
          ref={startAtKey ? firstRef : undefined}
          aria-label="API key"
          placeholder="API key"
          type="password"
          autoComplete="off"
          value={key}
          onPaste={takeCode}
          onChange={(event) => setKey(event.target.value)}
          className={FIELD}
        />
      </div>
      <p className="mt-2 text-pretty text-xs text-zinc-500">
        Both are under Connect, then API keys, in the Viam app. Kept until this
        app closes, never written to disk.
      </p>
      <div className="mt-3 flex gap-2">
        <button type="submit" className={`${PRIMARY} flex-1`}>
          <MorphLabel>{trying ? "Checking" : "Connect"}</MorphLabel>
        </button>
        <button type="button" onClick={onCancel} className={SECONDARY}>
          Cancel
        </button>
      </div>
    </form>
  );
}
