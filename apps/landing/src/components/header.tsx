"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import { REPO } from "~/lib/site";
import { BrandMark, Wordmark } from "./brand/brand-mark";

/**
 * The mark and the name, top left, and the source, top right: nothing else. Each
 * floats over the page on its own, so the link's difference blend reaches the page
 * behind it and reads on white and on the cards alike; the logo is white in its
 * indigo outline, which reads on both as it is. The logo waits while the hero's own
 * is on screen, so the name is never written twice, and both step aside while the
 * film of the app fills the screen (`[data-immersed]` in globals.css).
 */
export function Header() {
  const [heroBrandShown, setHeroBrandShown] = useState(false);

  useEffect(() => {
    const brand = document.querySelector("[data-hero-brand]");
    if (!brand) return;
    const observer = new IntersectionObserver(([entry]) => {
      if (entry) setHeroBrandShown(entry.isIntersecting);
    });
    observer.observe(brand);
    return () => observer.disconnect();
  }, []);

  return (
    <>
      <a
        href="#top"
        aria-label="Disrupt, to the top"
        className={clsx(
          "site-header group/brand fixed top-3.5 left-4 z-20 flex items-center gap-2 rounded-full p-1 transition-opacity duration-200 md:left-5",
          heroBrandShown && "pointer-events-none opacity-0",
        )}
      >
        <BrandMark className="h-7" />
        <Wordmark className="h-7" />
      </a>
      <a
        href={REPO}
        className="site-header fixed top-3 right-2 z-20 flex h-10 items-center px-3 text-sm font-medium text-white mix-blend-difference transition-opacity duration-200 hover:underline hover:underline-offset-4 md:right-3"
      >
        GitHub
      </a>
    </>
  );
}
