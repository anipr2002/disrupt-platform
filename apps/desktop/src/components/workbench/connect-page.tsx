"use client";

import type { AgentsStatus, MachineStatus } from "@/lib/datalink/client";
import { connectLines } from "@/lib/workbench/agents";
import { NUMBER } from "../ui/styles";
import { CopyLine } from "./copy-line";
import { Page, PartTitle } from "./page";
import { SdkCodeView } from "./sdk-code-view";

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
        <PartTitle>From your own code</PartTitle>
        <SdkCodeView target={{ address, keyId: status.keyId }} />
      </section>

      <section className="mt-8">
        <PartTitle>Log and configuration</PartTitle>
        <AccessLines status={status} />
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

/**
 * Whether this machine's log and configuration reach this app, and how to make them
 * when they do not: viam-server's own API serves neither, so Disrupt's module must
 * run beside it, with viam-server writing its log to a file.
 */
function AccessLines({ status }: { status: MachineStatus }) {
  if (status.run) {
    return (
      <p className="mt-2 text-pretty text-zinc-500">
        Disrupt runs this machine, so it reads both itself.
      </p>
    );
  }
  const access = status.access;
  if (!access) {
    return (
      <div data-testid="connect-no-access" className="mt-2 text-pretty">
        <p className="text-zinc-500">
          viam-server's API serves neither. Run Disrupt's module beside it, with
          this service under the machine's services, and start viam-server with{" "}
          <code className={NUMBER}>-log-file</code>:
        </p>
        <CopyLine line={ACCESS_SERVICE} label="Copy the service" />
      </div>
    );
  }
  const config = access.configFile !== null && access.configProblem === null;
  return (
    <ul data-testid="connect-access" className="mt-2 flex flex-col gap-1">
      <li>
        <span className="text-zinc-500">Log </span>
        {access.logFile && !access.logProblem ? (
          <span className={NUMBER}>{access.logFile}</span>
        ) : (
          <span className="text-zinc-500">{access.logProblem}</span>
        )}
      </li>
      <li>
        <span className="text-zinc-500">Configuration </span>
        {config ? (
          <span className={NUMBER}>{access.configFile}</span>
        ) : (
          <span className="text-zinc-500">{access.configProblem}</span>
        )}
        {config && !access.editable && (
          <span className="text-zinc-500">, to read: {access.editProblem}</span>
        )}
      </li>
    </ul>
  );
}

/** The access service as a machine's configuration lists it under `services`. */
const ACCESS_SERVICE =
  '{ "name": "disrupt", "api": "rdk:service:generic", "model": "disrupt:robot:access" }';
