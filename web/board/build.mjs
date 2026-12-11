// Build the Board (web/board/main.jsx + Excalidraw + React) into crates/aocsql/ui/board/,
// which `aocsql ui` embeds and the browser edition copies. Run after upgrading Excalidraw:
//   npm --prefix web ci && node web/board/build.mjs
// The output is committed, so building aocsql never needs Node.

import { build } from "esbuild";
import { cp, mkdir, readdir, rm, stat, writeFile } from "node:fs/promises";

const root = new URL("../../", import.meta.url).pathname;
const out = root + "crates/aocsql/ui/board/";
const pkg = root + "web/node_modules/@excalidraw/excalidraw/";

await rm(out, { recursive: true, force: true });
await mkdir(out, { recursive: true });
await build({
  entryPoints: { board: root + "web/board/main.jsx" },
  outdir: out,
  bundle: true, splitting: true, format: "esm", platform: "browser", target: "es2022", minify: true,
  jsx: "automatic", legalComments: "linked", chunkNames: "chunks/[name]-[hash]", conditions: ["production"],
  loader: { ".woff2": "file", ".png": "dataurl", ".svg": "dataurl" },
  define: { "process.env.NODE_ENV": '"production"', "process.env.IS_PREACT": '"false"' },
  logLevel: "warning",
  plugins: [{
    name: "no-mermaid",
    setup(b) { b.onResolve({ filter: /^@excalidraw\/mermaid-to-excalidraw$/ }, () => ({ path: root + "web/board/no-mermaid.js" })); },
  }],
});
// Latin fonts only: the 12 MB CJK family (Xiaolai) falls back to the system font.
for (const family of await readdir(pkg + "dist/prod/fonts")) {
  if (family === "Xiaolai") continue;
  await cp(pkg + "dist/prod/fonts/" + family, out + "fonts/" + family, { recursive: true });
}
await writeFile(out + "LICENSES.txt", `The Board bundles Excalidraw ${(await import(pkg + "package.json", { with: { type: "json" } })).default.version} (MIT, https://github.com/excalidraw/excalidraw),
React (MIT) and their fonts (each under its own licence, see fonts/). Third-party notices: board.js.LEGAL.txt.
`);
let total = 0;
const walk = async (d) => { for (const f of await readdir(d)) { const p = d + "/" + f; const s = await stat(p); if (s.isDirectory()) await walk(p); else total += s.size; } };
await walk(out);
console.log(`crates/aocsql/ui/board: ${(total / 1e6).toFixed(1)} MB`);
