// Build the browser edition into dist/web (a static site for GitHub Pages).
//   cargo build -p aocsql-web --target wasm32-unknown-unknown --profile wasm
//   npm --prefix web ci && node web/build.mjs
// The page is the same index.html `aocsql ui` serves, switched to its in-page backend.

import { build } from "esbuild";
import { copyFile, cp, mkdir, readFile, rm, stat, writeFile } from "node:fs/promises";

const root = new URL("../", import.meta.url);
const at = (p) => new URL(p, root).pathname;
const out = at("dist/web/");
const wasm = at("target/wasm32-unknown-unknown/wasm/aocsql_web.wasm");

const version = /\[workspace\.package\][^[]*?version\s*=\s*"([^"]+)"/s.exec(await readFile(at("Cargo.toml"), "utf8"))?.[1];
if (!version) throw new Error("no [workspace.package] version in Cargo.toml");
try { await stat(wasm); } catch {
  throw new Error("build the WebAssembly first: cargo build -p aocsql-web --target wasm32-unknown-unknown --profile wasm");
}

await rm(out, { recursive: true, force: true });
await mkdir(out + "duckdb", { recursive: true });

await build({
  entryPoints: [at("web/src/main.js")],
  outfile: out + "aocsql-web.js",
  bundle: true, format: "esm", platform: "browser", target: "es2022", minify: true, sourcemap: true,
  loader: { ".sql": "text", ".md": "text" },
  define: { __AOCSQL_VERSION__: JSON.stringify(version) },
  logLevel: "warning",
});

const dist = at("web/node_modules/@duckdb/duckdb-wasm/dist/");
for (const f of ["duckdb-mvp.wasm", "duckdb-eh.wasm", "duckdb-browser-mvp.worker.js", "duckdb-browser-eh.worker.js"]) {
  await copyFile(dist + f, out + "duckdb/" + f);
}
await copyFile(wasm, out + "aocsql_web.wasm");
// The Board (Excalidraw), built by web/board/build.mjs into the app's UI folder.
await cp(at("crates/aocsql/ui/board"), out + "board", { recursive: true });

// The page: `aocsql ui`'s, with its backend in the page and a strict content policy.
// SQL can't reach the network: only this site and DuckDB's extension host are allowed.
const csp = [
  "default-src 'self'",
  "script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'",
  "worker-src 'self' blob:",
  "connect-src 'self' https://extensions.duckdb.org",
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self' data: blob:",
  "font-src 'self' data:",
  "frame-src 'none'",
  "object-src 'none'",
  "base-uri 'none'",
  "form-action 'none'",
].join("; ");
let html = await readFile(at("crates/aocsql/ui/index.html"), "utf8");
const swap = (from, to) => {
  if (!html.includes(from)) throw new Error(`index.html no longer contains ${from}`);
  html = html.replace(from, to);
};
swap('const TOKEN = "{{TOKEN}}";', 'const TOKEN = "";');
swap('"{{WEB}}"', '"1"');
swap("<title>aocsql</title>", `<title>aocsql · Advent of Code in SQL, in your browser</title>
<meta http-equiv="Content-Security-Policy" content="${csp}">
<meta name="description" content="Solve Advent of Code in SQL, in your browser: an editor with live results, tests, a CTE pipeline view and a recursive-query stepper, on DuckDB-Wasm. Nothing is uploaded.">
<meta name="referrer" content="no-referrer">
<script>window.aocsqlWebReady = new Promise(r => { window.aocsqlWebResolve = r; });</script>
<script type="module" src="./aocsql-web.js"></script>`);
await writeFile(out + "index.html", html);
await writeFile(out + ".nojekyll", "");

const size = async (f) => ((await stat(out + f)).size / 1e6).toFixed(1) + " MB";
console.log(`dist/web: aocsql ${version} · page ${await size("aocsql-web.js")} · core ${await size("aocsql_web.wasm")} · duckdb ${await size("duckdb/duckdb-eh.wasm")}`);
