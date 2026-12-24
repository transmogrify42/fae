// Puts the page together, for the desktop to serve. The result is kept in the repository,
// so that building Fae doesn't need any of this.

import { readFile, writeFile } from "node:fs/promises";
import { build } from "esbuild";

const license = await readFile("node_modules/capnp-es/LICENSE", "utf8");
await build({
  entryPoints: ["index.html", "console.html", "console.css", "console.ts", "page.css", "page.ts", "speaker.ts", "worker.ts"].map((name) => `src/${name}`),
  bundle: true,
  minify: true,
  format: "esm",
  target: "es2024",
  loader: { ".html": "copy" },
  banner: { js: `/* Part of this is capnp-es:\n\n${license}*/` },
  // The server has the picture and the typeface.
  external: ["*.webp", "*.woff2"],
  outdir: "../built",
  logLevel: "info",
});

// The managed service's page is the same, but asks for an account.
const page = await readFile("src/index.html", "utf8");
await writeFile("../built/service.html", page.replace("<html", "<html data-service"));
