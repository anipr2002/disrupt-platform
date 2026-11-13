import * as bulk from "@/components/icons/bulk.generated";

/** Every icon the app may use, with the name to import it by. */
export default function IconSheet() {
  const icons = Object.entries(bulk).sort(([a], [b]) => a.localeCompare(b));
  return (
    <main className="mx-auto max-w-5xl px-6 py-12 tracking-tight text-zinc-900">
      <h1 className="mb-1 text-xl font-semibold tracking-tighter">Icons</h1>
      <p className="mb-8 text-[13px] text-zinc-500">
        Neaticons Essential, bulk style. {icons.length} icons. Use only these.
      </p>
      <ul className="grid grid-cols-6 gap-1">
        {icons.map(([name, Icon]) => (
          <li
            key={name}
            className="flex h-20 flex-col items-center justify-center gap-2 rounded-xl text-zinc-700 hover:bg-zinc-50"
          >
            <Icon className="size-5" />
            <span className="max-w-full truncate px-1 text-[11px] text-zinc-500">
              {name.replace(/Icon$/, "")}
            </span>
          </li>
        ))}
      </ul>
    </main>
  );
}
