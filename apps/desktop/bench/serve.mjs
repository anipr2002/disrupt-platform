// Serves the production build in `out/` on 127.0.0.1, the way the desktop window loads
// it from disk, so the frame benchmark measures what people run and not the slower
// development build. Usage: `node bench/serve.mjs <port>`. `BENCH_OUT` names another
// build to serve, such as a copy kept to measure the app as it was before a change.

import { createReadStream, statSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, normalize } from "node:path";

const ROOT = process.env.BENCH_OUT
  ? `${process.env.BENCH_OUT.replace(/\/$/, "")}/`
  : new URL("../out/", import.meta.url).pathname;
const PORT = Number(process.argv[2] ?? 3190);
const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".css": "text/css",
  ".woff2": "font/woff2",
  ".svg": "image/svg+xml",
  ".json": "application/json",
  ".txt": "text/plain",
  ".ico": "image/x-icon",
};

/** The file a request path names, or null if it is not one inside `out/`. */
function fileFor(urlPath) {
  const clean = normalize(decodeURIComponent(urlPath.split("?")[0]));
  for (const candidate of [clean, `${clean}.html`, join(clean, "index.html")]) {
    const path = join(ROOT, candidate);
    if (!path.startsWith(ROOT)) return null;
    try {
      if (statSync(path).isFile()) return path;
    } catch {
      // Not this one; try the next way of naming it.
    }
  }
  return null;
}

createServer((request, response) => {
  const path = fileFor(request.url ?? "/");
  if (!path) {
    response.writeHead(404).end("not found");
    return;
  }
  response.writeHead(200, {
    "content-type": TYPES[extname(path)] ?? "application/octet-stream",
  });
  createReadStream(path).pipe(response);
}).listen(PORT, "127.0.0.1", () => {
  console.log(`serving out/ on http://127.0.0.1:${PORT}`);
});
