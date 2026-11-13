import { clsx } from "clsx";
import { HAIRLINE, PILL_BUTTON } from "@/components/ui/styles";

const FOUND = [
  { name: "bench-arm-01", address: "192.168.1.42", parts: "6 components" },
  { name: "rover-03", address: "192.168.1.57", parts: "9 components" },
];

/**
 * Mock-up: what the app shows before it is connected to anything. One decision to
 * make, so one column: machines it found, or an address typed by hand.
 */
export default function ConnectMock() {
  return (
    <main className="grid h-dvh place-items-center bg-white tracking-tight text-zinc-900">
      <div className="w-96">
        <h1 className="mb-1 text-xl font-semibold tracking-tighter">
          Connect to a machine
        </h1>
        <p className="mb-6 text-[13px] text-zinc-500">
          Found on this network. Nothing leaves your computer.
        </p>

        <ul className="mb-6 grid gap-1">
          {FOUND.map((machine, i) => (
            <li key={machine.name}>
              <button
                type="button"
                className={clsx(
                  "flex h-12 w-full items-center gap-3 rounded-xl px-3 text-left text-[13px]",
                  i === 0 ? "bg-zinc-100" : "hover:bg-zinc-50",
                )}
              >
                <span
                  aria-hidden
                  className="size-1.5 rounded-full bg-emerald-500"
                />
                <span className="font-medium tracking-tighter">
                  {machine.name}
                </span>
                <span className="tabular-nums text-zinc-400">
                  {machine.address}
                </span>
                <span className="ml-auto text-zinc-400">{machine.parts}</span>
              </button>
            </li>
          ))}
        </ul>

        <form className="flex gap-2">
          <input
            aria-label="Address of a machine"
            placeholder="Or type an address, like 192.168.1.42:8080"
            className={clsx(
              "h-9 min-w-0 flex-1 rounded-full px-3.5 text-[13px] outline-none placeholder:text-zinc-400",
              HAIRLINE,
            )}
          />
          <button
            type="button"
            className={clsx(
              PILL_BUTTON,
              "h-9 bg-zinc-900 px-4 font-medium text-white",
            )}
          >
            Connect
          </button>
        </form>

        <p className="mt-6 text-[13px] text-zinc-500">
          No robot to hand?{" "}
          <a href="/" className="text-zinc-900 underline underline-offset-2">
            Open the demo signals
          </a>
        </p>
      </div>
    </main>
  );
}
