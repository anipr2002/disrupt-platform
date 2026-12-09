import { LATEST, REPO } from "~/lib/site";

/** Who makes it, and where its code and releases are. */
export function Footer() {
  return (
    <footer className="flex flex-wrap justify-between gap-x-6 gap-y-2 px-[var(--edge)] pt-6 pb-[var(--edge)] text-sm text-[var(--muted)]">
      <p>©2026 Disrupt is an open-source project.</p>
      <ul className="flex gap-3">
        {[
          ["GitHub", REPO],
          ["Releases", LATEST],
          ["Issues", `${REPO}/issues`],
        ].map(([name, href]) => (
          <li key={name}>
            <a
              href={href}
              className="transition-colors duration-150 hover:text-[var(--fg)]"
            >
              {name}
            </a>
          </li>
        ))}
      </ul>
    </footer>
  );
}
