import { useCallback, useEffect, useState } from "react";
import { DataLink, type SignalInfo } from "@/lib/datalink/client";
import { resolveEndpoint } from "@/lib/datalink/endpoint";

export type EngineState =
  | { status: "connecting" }
  | { status: "live"; link: DataLink; signals: SignalInfo[] }
  | { status: "error"; message: string };

/**
 * Connects to the engine once, for as long as the calling component is mounted, and
 * reports what signals it has. `fail` lets whoever uses the link report that it has
 * stopped working.
 */
export function useEngine(): [EngineState, (message: string) => void] {
  const [state, setState] = useState<EngineState>({ status: "connecting" });

  useEffect(() => {
    // Aborted on unmount, which closes the link even if it is still connecting.
    const unmounted = new AbortController();
    const connect = async () => {
      const link = await DataLink.connect(
        await resolveEndpoint(),
        unmounted.signal,
      );
      const catalog = await link.catalog();
      if (!unmounted.signal.aborted) {
        setState({ status: "live", link, signals: catalog.signals });
      }
    };
    connect().catch((error: unknown) => {
      if (unmounted.signal.aborted) return;
      const message = error instanceof Error ? error.message : String(error);
      setState({ status: "error", message });
    });
    return () => unmounted.abort();
  }, []);

  const fail = useCallback(
    (message: string) => setState({ status: "error", message }),
    [],
  );
  return [state, fail];
}
