// Puts the page together, for the desktop to serve. The result is kept in the repository,
// so that building Fae doesn't need any of this.

import { readFile } from "node:fs/promises";
import { build } from "esbuild";

const license = await readFile("node_modules/capnp-es/LICENSE", "utf8");
await build({
  entryPoints: ["index.html", "page.css", "page.ts", "worker.ts"].map((name) => `src/${name}`),
  bundle: true,
  minify: true,
  format: "esm",
  target: "es2024",
  loader: { ".html": "copy" },
  banner: { js: `/* Part of this is capnp-es:\n\n${license}*/` },
  outdir: "../crates/fae-server/src/desktop/web",
  logLevel: "info",
});
