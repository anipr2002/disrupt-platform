import { LATEST, VERSION, versionNote } from "~/lib/site";
import { MakerMark } from "./brand/maker-marks";

const BUTTON =
  "flex size-[52px] items-center justify-center rounded-full bg-[var(--fg)] text-white transition-[opacity,scale] duration-150 ease-out hover:opacity-85 active:scale-[0.96] focus-visible:outline-2 focus-visible:outline-offset-3 focus-visible:outline-[var(--fg)] motion-reduce:active:scale-100";

/** The two downloads, as round buttons with their makers' marks, and the version. */
export function Download({ className }: { className?: string }) {
  const note = versionNote(VERSION);
  return (
    <div className={className}>
      <div className="flex justify-center gap-3">
        <a href={LATEST} aria-label="Download for macOS" className={BUTTON}>
          <MakerMark mark="apple" className="size-[21px] -translate-y-px" />
        </a>
        <a href={LATEST} aria-label="Download for Linux" className={BUTTON}>
          <MakerMark mark="linux" className="size-[21px]" />
        </a>
      </div>
      {note && (
        <p className="mt-3 text-center text-sm text-[var(--muted)]">{note}</p>
      )}
    </div>
  );
}
