"use client";

import { clsx } from "clsx";
import { useRef, useState } from "react";
import type { MachineHealth } from "@/lib/datalink/client";
import { partStateWords } from "@/lib/workbench/health";
import { kindOf } from "@/lib/workbench/machine";
import {
  addRemotePart,
  hiddenComponents,
  remotePartsOf,
  remoteStates,
  removeRemotePart,
} from "@/lib/workbench/machine-parts";
import { PlusIcon } from "../icons/bulk/plus";
import { XIcon } from "../icons/bulk/x";
import { FOCUS, PILL_BUTTON } from "../ui/styles";
import { FIELD, PRIMARY, SECONDARY } from "./connect-form";

/**
 * The machine's other parts: viam-servers elsewhere whose components this one offers
 * as its own. Listed with how each stands, added by address, or taken out. As with
 * components, each change is made to the text below and saved with it.
 */
export function ConfigParts({
  text,
  health = null,
  disabled,
  onChange,
}: {
  /** The configuration as it is being edited. */
  text: string;
  /** How each part of the running machine stands, as viam-server last said. */
  health?: MachineHealth | null;
  disabled: boolean;
  onChange: (text: string) => void;
}) {
  const remotes = remotePartsOf(text);
  const states = remoteStates(health);
  const hidden = hiddenComponents(health);
  const [adding, setAdding] = useState(false);
  const addButton = useRef<HTMLButtonElement>(null);

  const doneAdding = () => {
    setAdding(false);
    requestAnimationFrame(() => addButton.current?.focus());
  };

  return (
    <section aria-labelledby="config-parts" className="flex flex-col">
      <div className="flex h-7 items-center justify-between">
        <h3 id="config-parts" className="text-xs text-zinc-500">
          Remote parts
        </h3>
        {!adding && (
          <button
            ref={addButton}
            type="button"
            disabled={disabled || remotes === null}
            onClick={() => setAdding(true)}
            className={`${PILL_BUTTON} -mr-1 gap-1 px-2 text-zinc-600 hover:bg-zinc-100 hover:text-zinc-900 disabled:opacity-40`}
          >
            <PlusIcon className="size-3 text-zinc-400" />
            Add remote part
          </button>
        )}
      </div>

      {remotes !== null && remotes.length === 0 && !adding && (
        <p className="text-zinc-500">
          None. A remote part is another viam-server whose components this
          machine offers as its own.
        </p>
      )}

      {remotes !== null && remotes.length > 0 && (
        <ul
          aria-label="Remote parts in the file"
          className="-mx-1 flex flex-col"
        >
          {remotes.map((remote) => {
            const stands = states.get(remote.name);
            const failed = stands?.state === "unhealthy";
            const state = stands ? partStateWords(stands) : null;
            return (
              <li
                key={remote.name}
                data-remote={remote.name}
                data-state={stands?.state ?? "unknown"}
                className="group/remote shrink-0 rounded-lg px-1 hover:bg-zinc-50"
              >
                <div className="flex h-7 items-center gap-2">
                  <span
                    className={clsx(
                      "min-w-0 truncate font-medium tracking-tighter",
                      failed ? "text-red-600" : "text-zinc-900",
                    )}
                  >
                    {remote.name}
                  </span>
                  {state && !failed && (
                    <span className="shrink-0 text-zinc-400">{state}</span>
                  )}
                  <span className="ml-auto shrink-0 truncate text-zinc-400">
                    {remote.address}
                    {remote.prefix !== "" && ` · names start ${remote.prefix}`}
                  </span>
                  <button
                    type="button"
                    aria-label={`Remove ${remote.name}`}
                    disabled={disabled}
                    onClick={() => {
                      const removed = removeRemotePart(text, remote.name);
                      if ("text" in removed) onChange(removed.text);
                    }}
                    className={`grid size-5 shrink-0 place-items-center rounded text-zinc-400 opacity-0 transition-opacity duration-150 group-focus-within/remote:opacity-100 group-hover/remote:opacity-100 hover:bg-zinc-200 hover:text-zinc-700 motion-reduce:transition-none ${FOCUS}`}
                  >
                    <XIcon className="size-3" />
                  </button>
                </div>
                {failed && (
                  <p className="pb-1.5 text-xs break-words text-red-600 select-text">
                    {stands?.error ?? "Failed, with no reason given"}
                  </p>
                )}
              </li>
            );
          })}
        </ul>
      )}

      {hidden.length > 0 && (
        <ul
          aria-label="Components two parts share"
          className="mt-1 flex flex-col gap-1"
        >
          {hidden.map((component) => (
            <li
              key={`${component.api}|${component.name}`}
              className="text-xs text-zinc-700"
            >
              Two parts have a {kindOf(component.api)} called {component.name},
              and only one of them can be reached. Give one of the parts a
              prefix.
            </li>
          ))}
        </ul>
      )}

      {adding && (
        <AddRemotePart
          text={text}
          onAdd={(changed) => {
            onChange(changed);
            doneAdding();
          }}
          onCancel={doneAdding}
        />
      )}
    </section>
  );
}

/** Takes a name, an address and a prefix, and adds the remote to the text. */
function AddRemotePart({
  text,
  onAdd,
  onCancel,
}: {
  text: string;
  onAdd: (text: string) => void;
  onCancel: () => void;
}) {
  const [name, setName] = useState("");
  const [address, setAddress] = useState("");
  const [prefix, setPrefix] = useState("");
  const [problem, setProblem] = useState<string | null>(null);

  const field = (
    label: string,
    value: string,
    set: (value: string) => void,
    placeholder: string,
    focus = false,
  ) => (
    <input
      aria-label={label}
      placeholder={placeholder}
      // biome-ignore lint/a11y/noAutofocus: the form was asked for to type a name in
      autoFocus={focus}
      autoComplete="off"
      spellCheck={false}
      value={value}
      onChange={(event) => {
        set(event.target.value);
        setProblem(null);
      }}
      className={FIELD}
    />
  );

  return (
    <form
      aria-label="Add remote part"
      className="mt-1 flex flex-col gap-2"
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          onCancel();
        }
      }}
      onSubmit={(event) => {
        event.preventDefault();
        const added = addRemotePart(text, { name, address, prefix });
        if ("problem" in added) setProblem(added.problem);
        else onAdd(added.text);
      }}
    >
      <div className="flex gap-2">
        {field("Name", name, setName, "Name", true)}
        {field("Address", address, setAddress, "Address, as host:port")}
      </div>
      {field("Prefix", prefix, setPrefix, "Prefix for its names, optional")}
      {problem && (
        <p role="alert" className="text-xs text-red-600">
          {problem}
        </p>
      )}
      <div className="flex gap-2">
        <button type="submit" className={PRIMARY}>
          Add
        </button>
        <button type="button" onClick={onCancel} className={SECONDARY}>
          Cancel
        </button>
      </div>
    </form>
  );
}
