"use client";

/**
 * Keeps what the person chose places each base, per machine (`base-choices.ts`), tells
 * the engine whenever it holds something else for the machine connected, and gives the
 * Scene a way to choose. Mounted with the workbench, not the Scene, so a recording made
 * without opening the Scene keeps the person's choice too.
 */

import { useCallback, useEffect, useRef, useState } from "react";
import type {
  BaseChoice,
  DataLink,
  MachineStatus,
} from "@/lib/datalink/client";
import {
  BASE_CHOICES_KEY,
  type BaseChoices,
  choicesToSend,
  parseChoices,
  withChoice,
} from "./base-choices";

function load(): BaseChoices {
  try {
    return parseChoices(localStorage.getItem(BASE_CHOICES_KEY));
  } catch {
    return {};
  }
}

function save(choices: BaseChoices) {
  try {
    localStorage.setItem(BASE_CHOICES_KEY, JSON.stringify(choices));
  } catch {
    // Kept for this session only; the engine still has it.
  }
}

/** Chooses what places `base` of the machine connected now. */
export type ChooseBase = (base: string, choice: BaseChoice) => Promise<void>;

export function useBaseChoices(
  link: DataLink | null,
  status: MachineStatus | null,
): ChooseBase {
  const [choices, setChoices] = useState<BaseChoices>({});
  const choicesRef = useRef(choices);
  choicesRef.current = choices;
  useEffect(() => setChoices(load()), []);

  const address = status?.state === "connected" ? status.address : null;
  const placing = status?.frames?.bases;
  const pending =
    link && address && placing ? choicesToSend(choices, address, placing) : [];
  const key = JSON.stringify(pending);
  // biome-ignore lint/correctness/useExhaustiveDependencies: what is to be sent is the key
  useEffect(() => {
    if (!link || pending.length === 0) return;
    for (const { base, choice } of pending) {
      // Sent again at the next status if it did not take.
      link.placeBase(base, choice).catch(() => {});
    }
  }, [link, key]);

  return useCallback(
    async (base, choice) => {
      if (!link || !address) return;
      const next = withChoice(choicesRef.current, address, base, choice);
      save(next);
      setChoices(next);
      await link.placeBase(base, choice);
    },
    [link, address],
  );
}
