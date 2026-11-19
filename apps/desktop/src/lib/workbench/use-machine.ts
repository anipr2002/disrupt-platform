import { useCallback, useEffect, useRef, useState } from "react";
import type {
  ApiKey,
  DataLink,
  MachineStatus,
  SignalInfo,
  Stopped,
} from "@/lib/datalink/client";
import { componentsOf } from "./machine";
import {
  forget,
  parseRecent,
  RECENT_KEY,
  type RecentMachine,
  remember,
  serializeRecent,
} from "./recent-machines";

/** How often the machine connection is asked how it is doing. */
const EVERY_MS = 500;

export interface MachineView {
  /** What the machine connection is doing, or null until the engine has said. */
  status: MachineStatus | null;
  /** Every signal the engine has, kept up to date while a machine adds signals. */
  signals: SignalInfo[];
  /** Machines connected to before, newest first. */
  recent: RecentMachine[];
  connect: (address: string, key?: ApiKey) => Promise<void>;
  /** Starts viam-server from a configuration file on this computer and connects. */
  run: (config: string) => Promise<void>;
  disconnect: () => Promise<void>;
  /** Stops the machine, and says what became of each motion service's teleop. */
  stop: () => Promise<Stopped>;
  /** Takes a machine off the list, by its `recentId`. */
  forgetMachine: (id: string) => void;
}

/**
 * Follows the machine connection through `link`: its status, and the signals it adds
 * as it finds numbers to read. `initial` is the catalog the link opened with.
 *
 * Asks twice a second, one question at a time, so a slow engine is never asked again
 * before it has answered.
 */
export function useMachine(
  link: DataLink | null,
  initial: SignalInfo[] | null,
  fail: (message: string) => void,
): MachineView {
  const [status, setStatus] = useState<MachineStatus | null>(null);
  const [signals, setSignals] = useState<SignalInfo[]>(initial ?? []);
  const known = useRef(initial?.length ?? 0);
  const asked = useRef<() => void>(() => {});

  useEffect(() => {
    if (initial) {
      known.current = initial.length;
      setSignals(initial);
    }
  }, [initial]);

  useEffect(() => {
    if (!link) return;
    let current = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    // One question at a time: a check asked for while one is out runs right after it.
    let busy = false;
    let again = false;
    const check = async () => {
      if (busy) {
        again = true;
        return;
      }
      busy = true;
      clearTimeout(timer);
      try {
        const now = await link.machine();
        if (!current) return;
        setStatus((before) =>
          JSON.stringify(before) === JSON.stringify(now) ? before : now,
        );
        // Signals are only ever added, so a new count means new signals.
        if (now.state !== "idle") {
          const catalog = await link.catalog();
          if (current && catalog.signals.length !== known.current) {
            known.current = catalog.signals.length;
            setSignals(catalog.signals);
          }
        }
      } catch (error) {
        if (current)
          fail(error instanceof Error ? error.message : String(error));
        return;
      } finally {
        busy = false;
      }
      if (!current) return;
      if (again) {
        again = false;
        void check();
      } else {
        timer = setTimeout(check, EVERY_MS);
      }
    };
    asked.current = () => void check();
    void check();
    return () => {
      current = false;
      clearTimeout(timer);
      asked.current = () => {};
    };
  }, [link, fail]);

  // A machine joins the recent list once it has actually been reached.
  const [recent, setRecent] = useState<RecentMachine[]>([]);
  useEffect(() => {
    setRecent(parseRecent(localStorage.getItem(RECENT_KEY)));
  }, []);
  const keep = useCallback(
    (change: (list: RecentMachine[]) => RecentMachine[]) => {
      setRecent((list) => {
        const next = change(list);
        localStorage.setItem(RECENT_KEY, serializeRecent(next));
        return next;
      });
    },
    [],
  );
  // Remembered again whenever what identifies it changes: its key or its components.
  const reached =
    status?.state === "connected" && status.address
      ? JSON.stringify([
          status.address,
          status.keyId,
          componentsOf(status.resources).map((component) => component.name),
          status.run?.config ?? null,
        ])
      : null;
  useEffect(() => {
    if (!reached) return;
    const [address, keyId, components, config] = JSON.parse(reached) as [
      string,
      string | null,
      string[],
      string | null,
    ];
    keep((list) =>
      remember(list, {
        address,
        keyId,
        components,
        seenAt: Date.now(),
        config,
      }),
    );
  }, [reached, keep]);

  const forgetMachine = useCallback(
    (id: string) => keep((list) => forget(list, id)),
    [keep],
  );

  const run = useCallback(
    async (config: string) => {
      if (!link) return;
      setStatus(await link.runMachine(config));
      asked.current();
    },
    [link],
  );

  const connect = useCallback(
    async (address: string, key?: ApiKey) => {
      if (!link) return;
      setStatus(await link.connectMachine(address, key));
      asked.current();
    },
    [link],
  );

  const disconnect = useCallback(async () => {
    if (!link) return;
    setStatus(await link.disconnectMachine());
    asked.current();
  }, [link]);

  const stop = useCallback(
    async (): Promise<Stopped> => (link ? link.stop() : { teleop: [] }),
    [link],
  );

  return {
    status,
    signals,
    recent,
    connect,
    run,
    disconnect,
    stop,
    forgetMachine,
  };
}
