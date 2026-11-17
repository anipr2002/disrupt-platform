"use client";

import { useCallback, useEffect, useState } from "react";
import type {
  DataLink,
  MachineParts,
  MadeMachine,
  MadeMachines,
} from "@/lib/datalink/client";

export interface MadeMachinesControls {
  /** What the engine last said; null until it has answered. */
  made: MadeMachines | null;
  /** Reads the folder again, as after a configuration was saved. */
  refresh: () => void;
  /** Makes a machine; it is listed once the engine answers. */
  make: (name: string, parts: MachineParts) => Promise<MadeMachine>;
  /** Deletes the machine called `name`. */
  remove: (name: string) => Promise<void>;
}

/** The machines this app made, from the engine on `link`, kept up to date with changes made here. */
export function useMadeMachines(link: DataLink | null): MadeMachinesControls {
  const [made, setMade] = useState<MadeMachines | null>(null);

  const refresh = useCallback(() => {
    // Not knowing is shown as nothing listed; the next look may answer.
    link?.madeMachines().then(setMade, () => {});
  }, [link]);

  useEffect(() => {
    setMade(null);
    refresh();
  }, [refresh]);

  const make = useCallback(
    async (name: string, parts: MachineParts) => {
      if (!link) throw new Error("not connected to the engine");
      const machine = await link.newMachine(name, parts);
      refresh();
      return machine;
    },
    [link, refresh],
  );

  const remove = useCallback(
    async (name: string) => {
      if (!link) throw new Error("not connected to the engine");
      setMade(await link.deleteMachine(name));
    },
    [link],
  );

  return { made, refresh, make, remove };
}
