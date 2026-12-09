import { BrandMark, Wordmark } from "./brand/brand-mark";
import { Download } from "./download";
import { HeroFilm } from "./film/hero-film";

/**
 * The top of the page: the logo, one sentence of what this is and one of why, the
 * downloads, and the app itself, filmed playing a recording, which grows to fill the
 * screen as the page scrolls.
 */
export function Hero() {
  return (
    <section id="top" className="page-wash">
      <div className="flex flex-col items-center px-6 pt-28 pb-12 text-center md:pt-36">
        <span
          data-hero-brand
          className="group/brand rise-once mb-7 flex items-center gap-3"
        >
          <BrandMark className="h-14" />
          <Wordmark className="h-14" />
        </span>
        <h1
          className="rise-once max-w-[44ch] text-[clamp(1.125rem,1rem+0.4vw,1.375rem)] leading-[1.25] font-medium tracking-[-0.015em]"
          style={{ animationDelay: "60ms" }}
        >
          Disrupt is an open-source workbench for robot data.
        </h1>
        <p
          className="rise-once mt-1 max-w-[46ch] text-[clamp(1.125rem,1rem+0.4vw,1.375rem)] leading-[1.25] tracking-[-0.015em] text-[var(--muted)]"
          style={{ animationDelay: "120ms" }}
        >
          It reads the bridges, recordings and layouts your current tools read,
          and runs the paid parts on your own machines.
        </p>
        <Download className="rise-once mt-6" />
      </div>
      {/* Faded in without moving: a transform here would hold the film's dark,
        fixed to the screen, to this box instead. */}
      <div className="appear-once" style={{ animationDelay: "240ms" }}>
        <HeroFilm />
      </div>
    </section>
  );
}
