"use client";

import type { AgentsStatus, MachineStatus } from "@/lib/datalink/client";
import { connectLines } from "@/lib/workbench/agents";
import { CopyLine } from "./copy-line";
import { Page, PartTitle } from "./page";

/**
 * How to reach the open machine from elsewhere: its address and the API key it was
 * reached with, for your own code, and the line that lets an agent on this computer
 * reach it through this app.
 */
export function ConnectPage({
  status,
  agents,
}: {
  status: MachineStatus;
  agents: AgentsStatus | null;
}) {
  const address = status.address ?? "";
  return (
    <Page
      title="Connect"
      description={`How to reach ${address} from your own code or an agent.`}
    >
      <section className="mt-8">
        <PartTitle>Address</PartTitle>
        <CopyLine line={address} label="Copy the address" />
        {status.run && (
          <p className="mt-2 break-all text-zinc-500">
            Served by the viam-server Disrupt runs from {status.run.config}. It
            stops when Disrupt does.
          </p>
        )}
      </section>

      <section className="mt-8">
        <PartTitle>API key</PartTitle>
        {status.keyId ? (
          <>
            <CopyLine line={status.keyId} label="Copy the API key ID" />
            <p className="mt-2 text-pretty text-zinc-500">
              The ID of the key this app used. The key itself is under Connect,
              then API keys, in the Viam app; this app keeps it in memory only
              and cannot show it.
            </p>
          </>
        ) : (
          <p data-testid="connect-no-key" className="mt-2 text-zinc-500">
            It asks for no API key.
          </p>
        )}
      </section>

      <section className="mt-8">
        <PartTitle>From an agent on this computer</PartTitle>
        <p className="mt-2 text-pretty text-zinc-500">
          An agent reaches whichever machine is open here, through this app and
          within the rules under Agents.
        </p>
        {agents?.command ? (
          <ul className="mt-2 flex flex-col gap-3">
            {connectLines(agents.command).map(({ agent, line }) => (
              <li key={agent}>
                <p>{agent}</p>
                <CopyLine line={line} label={`Copy the line for ${agent}`} />
              </li>
            ))}
          </ul>
        ) : (
          <p className="mt-2 text-pretty text-zinc-500">
            Agents cannot reach this app: {agents?.problem ?? "still starting"}.
          </p>
        )}
      </section>
    </Page>
  );
}
