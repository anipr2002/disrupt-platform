"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import { useEffect, useState } from "react";
import { onVariableAsked } from "@/lib/dashboard/ask-variable";
import {
  isVariableName,
  kindOf,
  textOfValue,
  type Variables,
  valueOfText,
} from "@/lib/dashboard/variables";
import { XIcon } from "../icons/bulk/x";
import {
  FLOATING,
  FOCUS,
  HAIRLINE,
  NUMBER,
  PILL_BUTTON,
  PRESS,
} from "../ui/styles";

const POPUP = `w-96 origin-(--transform-origin) rounded-[20px] bg-white p-2 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`;
const FIELD = `h-7 min-w-0 rounded-lg bg-zinc-100 px-2 text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`;

/**
 * The dashboard's variables, summoned from its bar: each name with its value, edited
 * in place (JSON, or text as typed), taken away, or added. Message paths read them as
 * `$name`; a Variable Slider sets one as it is dragged, and the list follows.
 */
export function VariablesPopover({
  variables,
  onChange,
}: {
  variables: Variables;
  onChange: (next: Variables) => void;
}) {
  const [open, setOpen] = useState(false);
  /** A name asked for from elsewhere (`askForVariable`), to fill in; `n` tells asks apart. */
  const [asked, setAsked] = useState({ name: "", n: 0 });
  useEffect(
    () =>
      onVariableAsked((name) => {
        setAsked((now) => ({ name, n: now.n + 1 }));
        setOpen(true);
      }),
    [],
  );
  const names = Object.keys(variables);
  const set = (name: string, value: unknown) =>
    onChange({ ...variables, [name]: value });
  const remove = (name: string) => {
    const { [name]: _, ...rest } = variables;
    onChange(rest);
  };

  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      {/* In the bar only while there are variables or they are being changed; else
        opened from the page's menu or by a panel asking for one (the owner's ask,
        2026-12-09, to quiet the bar). */}
      {(names.length > 0 || open) && (
        <Popover.Trigger
          data-testid="variables"
          className={clsx(
            PILL_BUTTON,
            "gap-1.5 px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900",
          )}
        >
          Variables
          {names.length > 0 && (
            <span className="text-zinc-400 tabular-nums">{names.length}</span>
          )}
        </Popover.Trigger>
      )}
      <Popover.Portal>
        <Popover.Positioner
          side="bottom"
          align="start"
          sideOffset={6}
          className="z-50"
        >
          <Popover.Popup data-testid="variables-list" className={POPUP}>
            <Popover.Title className="px-2.5 pt-1 pb-2 font-medium">
              Variables
            </Popover.Title>
            {names.length === 0 ? (
              <p className="px-2.5 pb-2 text-pretty text-zinc-500">
                None yet. A message path reads one as $name, as{" "}
                <span className={NUMBER}>/arm.joints[$i]</span> or{" "}
                <span className={NUMBER}>{"{id==$robot}"}</span>.
              </p>
            ) : (
              <ul className="flex max-h-80 flex-col overflow-y-auto">
                {names.map((name) => (
                  <Row
                    key={name}
                    name={name}
                    value={variables[name]}
                    onSet={(value) => set(name, value)}
                    onRemove={() => remove(name)}
                  />
                ))}
              </ul>
            )}
            <Adder
              key={asked.n}
              initialName={asked.name}
              focus={asked.n > 0}
              taken={(name) => Object.hasOwn(variables, name)}
              onAdd={set}
            />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** One variable: its name, its value edited in place, and a way to take it away. */
function Row({
  name,
  value,
  onSet,
  onRemove,
}: {
  name: string;
  value: unknown;
  onSet: (value: unknown) => void;
  onRemove: () => void;
}) {
  const shown = textOfValue(value);
  const [draft, setDraft] = useState(shown);
  const [editing, setEditing] = useState(false);
  // Follows the value while it is not being edited, as when a slider moves it.
  useEffect(() => {
    if (!editing) setDraft(shown);
  }, [shown, editing]);
  const commit = () => {
    setEditing(false);
    if (draft !== shown) onSet(valueOfText(draft));
  };
  return (
    <li
      data-testid="variable"
      data-name={name}
      className="group flex h-9 items-center gap-2 rounded-xl px-2.5 hover:bg-zinc-50"
    >
      <span className="w-28 shrink-0 truncate" title={`$${name}`}>
        <span className="text-zinc-400">$</span>
        {name}
      </span>
      <input
        aria-label={`Value of ${name}`}
        value={draft}
        onFocus={() => setEditing(true)}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") event.currentTarget.blur();
          if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            setDraft(shown);
            setEditing(false);
            event.currentTarget.blur();
          }
        }}
        className={clsx(FIELD, NUMBER, "flex-1")}
      />
      <span className="w-14 shrink-0 text-right text-[12px] text-zinc-400">
        {kindOf(value)}
      </span>
      <button
        type="button"
        aria-label={`Take away ${name}`}
        title="Take it away"
        onClick={onRemove}
        className={clsx(
          "grid size-6 shrink-0 place-items-center rounded-md text-zinc-400 opacity-0 group-hover:opacity-100 hover:bg-zinc-200 hover:text-zinc-700 focus-visible:opacity-100",
          PRESS,
          FOCUS,
        )}
      >
        <XIcon className="size-3" />
      </button>
    </li>
  );
}

/** A new variable: a name a path can use, and its first value. */
function Adder({
  initialName = "",
  focus = false,
  taken,
  onAdd,
}: {
  /** A name asked for, filled in. */
  initialName?: string;
  /** Asked for from elsewhere: the field to fill next takes the keyboard. */
  focus?: boolean;
  taken: (name: string) => boolean;
  onAdd: (name: string, value: unknown) => void;
}) {
  const [name, setName] = useState(initialName);
  const [value, setValue] = useState("");
  const trimmed = name.trim();
  const problem =
    trimmed === ""
      ? null
      : !isVariableName(trimmed)
        ? "A name is letters, digits and _, not starting with a digit, so a path can name it."
        : taken(trimmed)
          ? `$${trimmed} is set already; change its value above.`
          : null;
  return (
    <form
      className="mt-1 flex flex-col gap-1 border-t border-zinc-100 px-1 pt-2"
      onSubmit={(event) => {
        event.preventDefault();
        if (trimmed === "" || problem) return;
        onAdd(trimmed, valueOfText(value));
        setName("");
        setValue("");
      }}
    >
      <div className="flex items-center gap-1.5">
        <input
          aria-label="New variable's name"
          // biome-ignore lint/a11y/noAutofocus: asked for, to name a new variable
          autoFocus={focus && initialName === ""}
          placeholder="name"
          value={name}
          onChange={(event) => setName(event.target.value)}
          className={clsx(FIELD, "w-28")}
        />
        <input
          aria-label="New variable's value"
          // biome-ignore lint/a11y/noAutofocus: asked for, with its name given
          autoFocus={focus && initialName !== ""}
          placeholder="value: 2, robot1, [1, 2]"
          value={value}
          onChange={(event) => setValue(event.target.value)}
          className={clsx(FIELD, NUMBER, "flex-1")}
        />
        <button
          type="submit"
          data-testid="variable-add"
          disabled={trimmed === "" || problem !== null}
          className={clsx(
            PILL_BUTTON,
            HAIRLINE,
            "px-3 text-zinc-700 hover:bg-zinc-50 disabled:opacity-40",
          )}
        >
          Add
        </button>
      </div>
      {problem && (
        <p className="px-1 text-[12px] text-pretty text-zinc-500">{problem}</p>
      )}
    </form>
  );
}
