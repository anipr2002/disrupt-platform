"use client";

import { useEffect, useState } from "react";
import type { DataLink, MachineStatus } from "@/lib/datalink/client";
import { takenNames } from "./config-parts";
import {
  type PartOf,
  partOf,
  type RemotePart,
  remotePartsOf,
} from "./machine-parts";

/**
 * Which part each component of the connected machine is on, worked out from its
 * configuration, which the app can read only for a machine it runs or one with
 * Disrupt's access service. Read again whenever what is on the machine changes, as it
 * does when the configuration is saved. Says `unknown` for everything otherwise.
 */
export function useMachineParts(
  link: DataLink | null,
  status: MachineStatus | null,
): (name: string) => PartOf {
  const [known, setKnown] = useState<{
    own: string[];
    remotes: RemotePart[];
  } | null>(null);
  const readable =
    status?.state === "connected" &&
    (status.run !== null || status.access !== null);
  // What is on the machine, in a word, so a change of configuration reads it again.
  const onMachine = readable
    ? `${status.address}|${status.resources.map((r) => `${r.api}/${r.name}`).join(",")}`
    : null;

  useEffect(() => {
    if (!link || onMachine === null) {
      setKnown(null);
      return;
    }
    let current = true;
    link
      .config()
      .then(({ text }) => {
        const remotes = remotePartsOf(text);
        if (current) {
          setKnown(remotes ? { own: takenNames(text), remotes } : null);
        }
      })
      // Nothing to say which part is which; every component reads as unknown.
      .catch(() => {
        if (current) setKnown(null);
      });
    return () => {
      current = false;
    };
  }, [link, onMachine]);

  return (name) => partOf(name, known?.own ?? null, known?.remotes ?? null);
}
