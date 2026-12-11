// aocsql in the browser: the same UI as `aocsql ui`, with the local server's API answered
// here. SQL runs on DuckDB-Wasm; what SQL to run (statement splitting, CTE probes,
// recursive-CTE stepping, grids, error lines) comes from aocsql's own Rust, compiled to
// WebAssembly (crates/aocsql-web). Everything is stored in this browser (IndexedDB).
//
// adventofcode.com can't be reached from a web page (no CORS, and its sign-in cookie
// belongs to its own site), so inputs are pasted and answers are submitted on the site.

import * as duckdb from "@duckdb/duckdb-wasm";
import LIB_SQL from "../../crates/aocsql-core/assets/lib/duckdb/00_core.sql";
import PART_TEMPLATE from "../../crates/aocsql-core/assets/templates/part.sql";
import NOTES_TEMPLATE from "../../crates/aocsql-core/assets/templates/notes.md";

const VERSION = __AOCSQL_VERSION__;
const here = (p) => new URL(p, import.meta.url).href;

// ---------------------------------------------------------------- aocsql core (wasm)
const core = WebAssembly.instantiateStreaming(fetch(here("./aocsql_web.wasm")), {}).then(({ instance }) => {
  const ex = instance.exports, enc = new TextEncoder(), dec = new TextDecoder();
  return (req) => {
    const bytes = enc.encode(JSON.stringify(req));
    const p = ex.aocsql_alloc(bytes.length) >>> 0;
    new Uint8Array(ex.memory.buffer, p, bytes.length).set(bytes);
    const r = ex.aocsql_call(p, bytes.length) >>> 0;
    const n = new DataView(ex.memory.buffer).getUint32(r, true);
    const out = JSON.parse(dec.decode(new Uint8Array(ex.memory.buffer, r + 4, n)));
    ex.aocsql_free(r, n + 4);
    return out;
  };
});

// ---------------------------------------------------------------- engine (DuckDB-Wasm)
const BUNDLES = {
  mvp: { mainModule: here("./duckdb/duckdb-mvp.wasm"), mainWorker: here("./duckdb/duckdb-browser-mvp.worker.js") },
  eh: { mainModule: here("./duckdb/duckdb-eh.wasm"), mainWorker: here("./duckdb/duckdb-browser-eh.worker.js") },
};
const engine = (async () => {
  const bundle = await duckdb.selectBundle(BUNDLES);
  const db = new duckdb.AsyncDuckDB(new duckdb.VoidLogger(), new Worker(bundle.mainWorker));
  await db.instantiate(bundle.mainModule, bundle.pthreadWorker);
  const c = await db.connect();
  const v = (await c.query("SELECT version() AS v")).getChildAt(0).get(0);
  await c.close();
  return { db, version: `DuckDB ${v} (WebAssembly)` };
})();

let seq = 0;
const ms = (t) => performance.now() - t;

class Session {
  static async open() {
    const { db } = await engine;
    const s = new Session();
    s.db = db; s.conn = await db.connect(); s.name = `aocsql_${++seq}`;
    // Each run gets a fresh in-memory database, like the native runner.
    await s.conn.query(`ATTACH ':memory:' AS ${s.name}`);
    await s.conn.query(`USE ${s.name}`);
    return s;
  }
  async close() {
    try { await this.conn.query("USE memory"); await this.conn.query(`DETACH ${this.name}`); } catch { /* already gone */ }
    await this.conn.close();
  }
  async loadInput(raw) {
    const file = `${this.name}.txt`;
    await this.db.registerFileText(file, raw);
    try {
      await this.conn.query("CREATE TABLE input_raw (content VARCHAR)");
      await this.conn.query(`INSERT INTO input_raw SELECT content FROM read_text('${file}')`);
      await this.conn.query(raw === ""
        ? "CREATE TABLE input (lineno INTEGER, line VARCHAR)"
        : "CREATE TABLE input AS SELECT generate_subscripts(l, 1)::INTEGER AS lineno, unnest(l) AS line FROM (SELECT string_split(content, chr(10)) AS l FROM input_raw)");
    } finally { await this.db.dropFile(file); }
  }
  async execute(sql) {
    for (const st of (await core)({ op: "split", src: sql })) await this.conn.query(st.text);
  }
  // Values are rendered the way the native runner renders them: by DuckDB's own text
  // cast, except floating point, which Rust (and JS) print without a trailing ".0".
  async query(sql, maxRows) {
    let shape = null;
    try { shape = (await this.conn.query(`DESCRIBE ${sql}`)).toArray().map((r) => [String(r.column_name), String(r.column_type)]); } catch { /* not a query */ }
    let table;
    if (shape) {
      const cols = shape.map(([name, type], i) => `${/^(DOUBLE|FLOAT|REAL)$/.test(type) ? `#${i + 1}` : `#${i + 1}::VARCHAR`} AS ${quoteIdent(name)}`);
      table = await this.conn.query(`SELECT ${cols.join(", ")} FROM (${sql}) AS __aocsql_r LIMIT ${maxRows + 1}`);
    } else table = await this.conn.query(sql);
    const columns = table.schema.fields.map((f) => f.name);
    const n = Math.min(table.numRows, maxRows), rows = [];
    for (let i = 0; i < n; i++) rows.push(columns.map((_, j) => text(table.getChildAt(j).get(i))));
    return { columns, rows, truncated: table.numRows > maxRows };
  }
  async explain(sql) {
    const t = await this.conn.query(`EXPLAIN ANALYZE ${sql}`);
    return t.toArray().map((r) => String(Object.values(r)[1] ?? "")).join("\n");
  }
}
const quoteIdent = (s) => `"${String(s).replace(/"/g, '""')}"`;
function text(v) {
  if (v === null || v === undefined) return null;
  if (typeof v === "number") return Number.isNaN(v) ? "NaN" : Number.isFinite(v) ? String(v) : v > 0 ? "inf" : "-inf";
  return String(v);
}

// ---------------------------------------------------------------- storage (IndexedDB)
const idb = new Promise((resolve, reject) => {
  const r = indexedDB.open("aocsql", 1);
  r.onupgradeneeded = () => r.result.createObjectStore("days");
  r.onsuccess = () => resolve(r.result);
  r.onerror = () => reject(r.error);
});
async function tx(mode, fn) {
  const db = await idb;
  return new Promise((resolve, reject) => {
    const t = db.transaction("days", mode), store = t.objectStore("days");
    const req = fn(store);
    t.oncomplete = () => resolve(req?.result);
    t.onerror = () => reject(t.error);
  });
}
const getDay = (y, d) => tx("readonly", (s) => s.get(`${y}/${d}`));
const putDay = (rec) => tx("readwrite", (s) => s.put(rec, `${rec.year}/${rec.day}`));
const allDays = () => tx("readonly", (s) => s.getAll());
async function mustDay(a) {
  const rec = await getDay(a.year, a.day);
  if (!rec) throw new Error(`${a.year} day ${a.day} isn't started yet: start it in the calendar`);
  return rec;
}

// ---------------------------------------------------------------- days and inputs
const eventYear = () => { const now = new Date(Date.now() - 5 * 3600e3); return now.getUTCMonth() === 11 ? now.getUTCFullYear() : now.getUTCFullYear() - 1; };
const daysIn = (y) => (y >= 2025 ? 12 : 25);
const unlockAt = (y, d) => Date.UTC(y, 11, d, 5);
const url = (y, d) => `https://adventofcode.com/${y}/day/${d}`;
const render = (t, y, d, part, title) => t.replaceAll("{{year}}", y).replaceAll("{{day}}", d).replaceAll("{{day2}}", String(d).padStart(2, "0"))
  .replaceAll("{{part}}", part).replaceAll("{{title}}", title).replaceAll("{{url}}", url(y, d));
// Like aocsql_core::notes::starter.
const notesStarter = (rec, w) => w === "public"
  ? NOTES_TEMPLATE.replaceAll("{{year}}", rec.year).replaceAll("{{day}}", rec.day).replaceAll("{{title}}", rec.title || "").replaceAll(": \n", "\n")
  : `# ${rec.year}/${String(rec.day).padStart(2, "0")} private notes\n\nOnly in this browser.\n\n`;
const norm = (s) => s.split("\n").map((l) => l.trimEnd()).join("\n").trim();
const isStarter = (rec, part) => {
  const src = rec.files[`part${part}`];
  return src != null && [rec.title || "", ""].some((t) => norm(render(PART_TEMPLATE, rec.year, rec.day, part, t)) === norm(src));
};
// Like the native Input: CRLF → LF, trailing newlines dropped.
const normalizeInput = (s) => s.replace(/\r\n/g, "\n").replace(/\n+$/, "");

function cases(rec) {
  const out = rec.examples.map((e, i) => ({ id: `example:${i + 1}`, label: `example ${i + 1}`, input: e.input, expected: [e.part1 ?? null, e.part2 ?? null], real: false }));
  if (rec.input != null) out.push({ id: "input", label: "input", input: rec.input, expected: [rec.answers.part1 ?? null, rec.answers.part2 ?? null], real: true });
  return out;
}
function caseFor(rec, sel = "input") {
  const c = cases(rec).find((x) => x.id === sel);
  if (!c) throw new Error(sel === "input" ? "no input yet: paste it in the Puzzle tab" : `no ${sel.replace(":", " ")}`);
  return c;
}
const verdictOf = (answer, expected) => expected == null ? "unknown" : answer != null && answer.trim() === expected.trim() ? "pass" : "fail";

// ---------------------------------------------------------------- running
async function located(file, src, index, e) {
  const msg = e?.message ?? String(e);
  const line = (await core)({ op: "error_line", src, index, msg });
  return new Error(`${file}:${line}: ${msg}`);
}
async function runFile(sess, file, src) {
  const stmts = (await core)({ op: "split", src });
  for (let i = 0; i < stmts.length; i++) {
    try { await sess.conn.query(stmts[i].text); } catch (e) { throw await located(file, src, i, e); }
  }
}
// Fresh session with input, helper library and setup loaded; then the part's prefix.
async function prepared(rec, a, part) {
  const c = caseFor(rec, a.input ?? "input");
  const src = a.sql ?? rec.files[`part${part}`];
  const setup = a.setup ?? rec.files.setup;
  const stmts = (await core)({ op: "split", src: src ?? "" });
  if (!stmts.length) throw new Error(`part${part}.sql contains no statements`);
  const sess = await Session.open();
  const timing = { load: 0, lib: 0, setup: 0, solve: 0 };
  try {
    let t = performance.now(); await sess.loadInput(normalizeInput(c.input)); timing.load = ms(t);
    t = performance.now(); await runFile(sess, "lib/duckdb/00_core.sql", LIB_SQL); timing.lib = ms(t);
    t = performance.now(); if (setup?.trim()) await runFile(sess, "setup.sql", setup); timing.setup = ms(t);
    const file = `part${part}.sql`;
    t = performance.now();
    for (let i = 0; i < stmts.length - 1; i++) {
      try { await sess.conn.query(stmts[i].text); } catch (e) { throw await located(file, src, i, e); }
    }
    return { sess, c, timing, t, last: stmts[stmts.length - 1].text, fail: (e) => located(file, src, stmts.length - 1, e) };
  } catch (e) { await sess.close(); throw e; }
}
async function resultJson(r, limit) {
  return { columns: r.columns, rows: r.rows.slice(0, limit), truncated: r.truncated || r.rows.length > limit, grid: (await core)({ op: "grid", result: r }) };
}
async function evaluate(rec, a, part, maxRows = 50) {
  const p = await prepared(rec, a, part);
  try {
    let res;
    try { res = await p.sess.query(p.last, maxRows); } catch (e) { throw await p.fail(e); }
    p.timing.solve = ms(p.t);
    const answer = res.rows[0]?.[0]?.trim() ?? null;
    return { answer, res, timing: p.timing, c: p.c };
  } finally { await p.sess.close(); }
}

// ---------------------------------------------------------------- API
const DAY_ARGS = (a) => ({ year: +a.year, day: +a.day });
const H = {
  async meta() {
    return { version: VERSION, web: true, workspace: "this browser", default_engine: "duckdb", engines: ["duckdb"],
      theme: localStorage.getItem("aocsql:theme") ? JSON.parse(localStorage.getItem("aocsql:theme")) : null,
      language: { name: "sql", capabilities: ["run", "test", "inspect", "steps", "explain", "grid"] } };
  },
  async versions() { return { duckdb: (await engine).version }; },
  async prefs() { return { ok: true }; },
  async changes() { return { version: 0 }; },
  async "aoc/status"() {
    const y = eventYear(), years = []; for (let i = y; i >= 2015; i--) years.push(i);
    return { ok: true, web: true, session: null, user: null, event_year: y, years, git: { repo: false, hook: false, auto_commit: false } };
  },
  async calendar(a) {
    const year = +(a.year || eventYear()), recs = new Map((await allDays()).map((r) => [`${r.year}/${r.day}`, r]));
    const days = [];
    for (let d = 1; d <= daysIn(year); d++) {
      const r = recs.get(`${year}/${d}`);
      days.push({ year, day: d, title: r?.title || null, unlocked: Date.now() >= unlockAt(year, d), unlock_at: unlockAt(year, d),
        started: !!r, has_input: r?.input != null, stars: r ? ["part1", "part2"].filter((p) => r.answers[p]).length : 0 });
    }
    return { ok: true, year, now: Date.now(), days };
  },
  async "aoc/start"(a) {
    const { year, day } = DAY_ARGS(a);
    if (Date.now() < unlockAt(year, day)) throw new Error("this puzzle isn't unlocked yet");
    if (!(await getDay(year, day))) {
      await putDay({ year, day, title: "", engines: ["duckdb"], input: null, examples: [], answers: {}, rejected: [],
        files: { part1: render(PART_TEMPLATE, year, day, 1, ""), part2: render(PART_TEMPLATE, year, day, 2, ""), setup: null } });
    }
    return { ok: true, fetched: false, reason: "paste your input in the Puzzle tab" };
  },
  async days() {
    return (await allDays()).sort((x, y) => y.year - x.year || y.day - x.day).map((r) => ({ year: r.year, day: r.day, title: r.title,
      stars: ["part1", "part2"].filter((p) => r.answers[p]).length, engines: r.engines }));
  },
  async day(a) {
    const rec = await mustDay(a);
    const f = (k, name) => ({ name, content: rec.files[k] ?? null });
    return { year: rec.year, day: rec.day, title: rec.title, url: url(rec.year, rec.day), engines: rec.engines, tags: [],
      files: { part1: f("part1", "part1.sql"), part2: f("part2", "part2.sql"), setup: f("setup", "setup.sql") },
      inputs: cases(rec).map((c) => ({ id: c.id, label: c.label, expected: c.expected, guessed: false })),
      starter: [isStarter(rec, 1), isStarter(rec, 2)], answers: [rec.answers.part1 ?? null, rec.answers.part2 ?? null] };
  },
  async save(a) {
    const rec = await mustDay(a), m = /^(part1|part2|setup)\.sql$/.exec(a.name ?? "");
    if (!m) throw new Error(`refusing to write ${JSON.stringify(a.name)}: only part1/part2/setup.sql`);
    rec.files[m[1]] = a.content; await putDay(rec);
    return { ok: true };
  },
  async run(a) {
    const rec = await mustDay(a), part = +a.part || 1;
    let c; try { c = caseFor(rec, a.input); } catch (e) { return { ok: false, error: e.message, input: a.input }; }
    try {
      const r = await evaluate(rec, a, part, 500);
      return { ok: true, answer: r.answer, expected: c.expected[part - 1], verdict: verdictOf(r.answer, c.expected[part - 1]),
        timing: r.timing, result: await resultJson(r.res, 500), engine: (await engine).version, input: c.label };
    } catch (e) { return { ok: false, error: e.message, expected: c.expected[part - 1], input: c.label }; }
  },
  async test(a) {
    const rec = await mustDay(a), rows = [];
    for (const c of cases(rec)) {
      for (const p of [1, 2]) {
        if (!c.real && c.expected[p - 1] == null) continue;
        if (isStarter(rec, p)) { rows.push({ engine: "duckdb", input: c.label, part: p, verdict: "todo", expected: c.expected[p - 1] }); continue; }
        if (!rec.files[`part${p}`]?.trim()) continue;
        try {
          const r = await evaluate(rec, { input: c.id }, p);
          rows.push({ engine: "duckdb", input: c.label, part: p, verdict: verdictOf(r.answer, c.expected[p - 1]), answer: r.answer, expected: c.expected[p - 1], ms: r.timing.solve, error: null });
        } catch (e) { rows.push({ engine: "duckdb", input: c.label, part: p, verdict: "error", answer: null, expected: c.expected[p - 1], ms: null, error: e.message }); }
      }
    }
    return { ok: true, rows, engines: ["duckdb"], answers: [rec.answers.part1 ?? null, rec.answers.part2 ?? null] };
  },
  async inspect(a) {
    const rec = await mustDay(a), part = +a.part || 1, sample = 200;
    const p = await prepared(rec, a, part);
    try {
      const w = (await core)({ op: "with", sql: p.last });
      if (!w) throw new Error("the statement has no WITH clause to inspect");
      const ctes = [];
      for (let i = 0; i < w.ctes.length; i++) {
        const t = performance.now();
        let rows = null, error = null, smp = { columns: [], rows: [], truncated: false };
        try { rows = Number((await p.sess.query((await core)({ op: "probe", sql: p.last, index: i, tail: "SELECT count(*) FROM {cte}" }), 1)).rows[0]?.[0]); }
        catch (e) { error = e.message; }
        const cumulative = ms(t);
        if (!error) { try { smp = await p.sess.query((await core)({ op: "probe", sql: p.last, index: i, tail: `SELECT * FROM {cte} LIMIT ${sample}` }), sample); } catch { /* shown as empty */ } }
        ctes.push({ name: w.ctes[i].name, rows, ms: cumulative, recursive: w.ctes[i].recursive, error, sample: await resultJson(smp, 50),
          deps: w.ctes[i].deps, reads: w.ctes[i].reads });
      }
      const t = performance.now();
      let res; try { res = await p.sess.query(p.last, 200); } catch (e) { throw await p.fail(e); }
      return { ok: true, ctes, main_deps: w.main_deps, result: await resultJson(res, 50), result_ms: ms(t) };
    } catch (e) { return { ok: false, error: e.message }; } finally { await p.sess.close(); }
  },
  async steps(a) {
    const rec = await mustDay(a), part = +a.part || 1, maxIter = +a.max_iter || 2000, C = await core;
    const p = await prepared(rec, a, part);
    try {
      const plan = C({ op: "step_plan", sql: p.last, cte: a.cte, tables: ["__aocsql_w0", "__aocsql_w1"] });
      if (plan.error) throw new Error(plan.error);
      let base = null; try { base = await p.sess.query("SELECT r, c, ch FROM grid", 1_000_000); } catch { /* no grid */ }
      const baseLines = base ? C({ op: "grid", result: base }) : null;
      const frames = []; let budget = 8_000_000, truncated = false, converged = false;
      const observe = async (table, n, t) => {
        const elapsed = ms(t);
        const rows = Number((await p.sess.query(`SELECT count(*) FROM ${table}`, 1)).rows[0]?.[0] ?? 0);
        const smp = await p.sess.query(`SELECT * FROM ${table} LIMIT 100000`, 100000);
        let frame = budget > 0 ? C({ op: "frame", base: baseLines ? base : null, sample: smp }) : null;
        if (frame) { budget -= frame.reduce((s, l) => s + l.length, 0); truncated ||= budget <= 0; }
        frames.push({ n, rows, ms: elapsed, frame, columns: smp.columns, sample: smp.rows.slice(0, 20) });
        return rows;
      };
      let t = performance.now();
      await p.sess.execute(plan.anchor);
      await observe("__aocsql_w0", 0, t);
      for (let n = 1; n <= maxIter && frames.length < 5000; n++) {
        const [prev, into] = n % 2 ? ["__aocsql_w0", "__aocsql_w1"] : ["__aocsql_w1", "__aocsql_w0"];
        t = performance.now();
        await p.sess.execute(n % 2 ? plan.step_ab : plan.step_ba);
        const rows = await observe(into, n, t);
        if (rows === 0) { frames.pop(); converged = true; break; }
        await p.sess.execute(n % 2 ? plan.accumulate_b : plan.accumulate_a);
        void prev;
      }
      const total = Number((await p.sess.query(`SELECT count(*) FROM ${plan.all}`, 1)).rows[0]?.[0] ?? 0);
      return { ok: true, cte: plan.cte, iterations: frames, converged, total_rows: total, distinct: plan.distinct, using_key: plan.using_key,
        frames_truncated: truncated, base: baseLines };
    } catch (e) { return { ok: false, error: e.message }; } finally { await p.sess.close(); }
  },
  async explain(a) {
    const rec = await mustDay(a), p = await prepared(rec, a, +a.part || 1);
    try { return { ok: true, text: await p.sess.explain(p.last) }; } catch (e) { return { ok: false, error: e.message }; } finally { await p.sess.close(); }
  },
  async puzzle() { return { ok: true, html: null }; },
  async examples(a) {
    const rec = await mustDay(a);
    return { ok: true, examples: rec.examples.map((e, i) => ({ n: i + 1, file: `example ${i + 1}`, input: e.input, part1: e.part1 ?? null, part2: e.part2 ?? null, source: e.source ?? "manual" })) };
  },
  async "example/save"(a) {
    const rec = await mustDay(a), ans = (s) => (s ?? "").trim() || null;
    const p1 = ans(a.part1), p2 = ans(a.part2);
    if (!p1 && !p2) throw new Error("give the expected answer for part 1, part 2 or both");
    const input = a.input == null ? null : normalizeInput(a.input);
    if (input !== null && !input.trim()) throw new Error("the example input is empty");
    let n;
    if (a.n) {
      const e = rec.examples[a.n - 1]; if (!e) throw new Error(`there is no example ${a.n}`);
      Object.assign(e, { part1: p1, part2: p2, source: "manual" }); if (input !== null) e.input = input; n = a.n;
    } else {
      if (input === null) throw new Error("input");
      rec.examples.push({ input, part1: p1, part2: p2, source: "manual" }); n = rec.examples.length;
    }
    await putDay(rec); return { ok: true, n };
  },
  async "example/delete"(a) {
    const rec = await mustDay(a);
    if (!rec.examples[a.n - 1]) throw new Error(`there is no example ${a.n}`);
    rec.examples.splice(a.n - 1, 1); await putDay(rec); return { ok: true };
  },
  async "day/engines"(a) {
    if (!(a.engines ?? []).includes("duckdb")) throw new Error("keep at least one engine");
    return { ok: true, engines: ["duckdb"] };
  },
  async techniques(a) {
    const C = await core, catalog = C({ op: "catalog" });
    const of = (rec) => {
      const src = ["part1", "part2", "setup"].filter((k) => rec.files[k] && !(k !== "setup" && isStarter(rec, +k.slice(4)))).map((k) => rec.files[k]).join("\n;\n");
      return { detected: C({ op: "techniques", src }), tags: rec.tags ?? [] };
    };
    const uses = new Map();
    for (const rec of (await allDays()).sort((x, y) => x.year - y.year || x.day - y.day)) {
      const t = of(rec), stars = ["part1", "part2"].filter((p) => rec.answers[p]).length;
      for (const id of [...t.detected, ...t.tags.filter((x) => !t.detected.includes(x))]) {
        if (!uses.has(id)) uses.set(id, []);
        uses.get(id).push({ year: rec.year, day: rec.day, title: rec.title, stars, detected: t.detected.includes(id), tagged: t.tags.includes(id), notes: !!rec.notes?.public });
      }
    }
    const index = catalog.map((c) => ({ ...c, days: uses.get(c.id) ?? [] }));
    for (const [id, days] of [...uses].filter(([id]) => !catalog.some((c) => c.id === id)).sort()) index.push({ id, title: id, about: "", detected: false, days });
    const rec = a.year && a.day ? await getDay(+a.year, +a.day) : null;
    return { ok: true, catalog, index, day: rec ? of(rec) : null };
  },
  async "day/tags"(a) {
    const rec = await mustDay(a), tags = (a.tags ?? []).map((t) => String(t).trim().toLowerCase());
    const bad = tags.find((t) => !/^[a-z0-9](?:[a-z0-9-]{0,38}[a-z0-9])?$/.test(t));
    if (bad !== undefined) throw new Error(`not a tag: ${JSON.stringify(bad)} (lowercase letters, digits and dashes)`);
    rec.tags = [...new Set(tags)]; await putDay(rec); return { ok: true, tags: rec.tags };
  },
  async board(a) { const rec = await mustDay(a); return { ok: true, content: rec.board ?? null, path: "board (this day)" }; },
  async "board/save"(a) {
    const rec = await mustDay(a), json = String(a.content ?? "");
    if (json.length > 25 * 1024 * 1024) throw new Error("the board is over 25 MB (pictures count)");
    let scene; try { scene = JSON.parse(json); } catch { throw new Error("the board isn't valid JSON"); }
    if (scene.type !== "excalidraw" || !Array.isArray(scene.elements)) throw new Error("not an Excalidraw scene");
    const drawn = scene.elements.some((e) => e.isDeleted !== true);
    if (drawn) rec.board = json; else delete rec.board;
    await putDay(rec); return { ok: true, exists: drawn };
  },
  async notes(a) {
    const rec = await mustDay(a), n = rec.notes ?? {};
    const one = (w) => ({ content: n[w] ?? null, starter: notesStarter(rec, w), path: w === "public" ? "notes (with the solution)" : "private notes" });
    return { ok: true, public: one("public"), private: one("private") };
  },
  async "notes/save"(a) {
    const rec = await mustDay(a), w = a.which === "private" ? "private" : "public", text = String(a.content ?? "");
    rec.notes ??= {};
    const empty = !text.trim() || text.trim() === notesStarter(rec, w).trim();
    if (empty) delete rec.notes[w]; else rec.notes[w] = text.endsWith("\n") ? text : text + "\n";
    await putDay(rec); return { ok: true, exists: !empty };
  },
  // Browser-only: the input, a day's title, and answers checked on adventofcode.com.
  async "web/input"(a) {
    const rec = await mustDay(a), input = normalizeInput(a.input ?? "");
    rec.input = input.trim() ? input : null;
    if (a.title !== undefined) rec.title = String(a.title).trim();
    await putDay(rec); return { ok: true, lines: rec.input ? rec.input.split("\n").length : 0 };
  },
  async "web/input-text"(a) { const rec = await mustDay(a); return { ok: true, input: rec.input, title: rec.title }; },
  async "web/guard"(a) {
    const rec = await mustDay(a), part = +a.part, mine = String(a.answer ?? "").trim();
    const known = rec.answers[`part${part}`];
    if (known) return { ok: true, status: "known", matches: known.trim() === mine };
    const rej = rec.rejected.filter((r) => r.part === part);
    const same = rej.find((r) => r.answer.trim() === mine);
    if (same) return { ok: true, status: "blocked", reason: `${mine} was already rejected${same.hint ? ` (${same.hint})` : ""}` };
    if (/^-?\d+$/.test(mine)) {
      const n = BigInt(mine);
      for (const r of rej) {
        if (!/^-?\d+$/.test(r.answer.trim())) continue;
        const v = BigInt(r.answer.trim());
        if (r.hint === "too high" && n >= v) return { ok: true, status: "blocked", reason: `${v} was too high, and ${n} >= ${v}` };
        if (r.hint === "too low" && n <= v) return { ok: true, status: "blocked", reason: `${v} was too low, and ${n} <= ${v}` };
      }
    }
    return { ok: true, status: "submit" };
  },
  async "web/record"(a) {
    const rec = await mustDay(a), part = +a.part, answer = String(a.answer ?? "").trim();
    if (a.correct) rec.answers[`part${part}`] = answer;
    else rec.rejected.push({ part, answer, hint: a.hint || null, at: new Date().toISOString() });
    await putDay(rec); return { ok: true };
  },
  async "web/export"() { return { ok: true, data: { format: "aocsql-web/1", exported: new Date().toISOString(), days: await allDays() } }; },
  async "web/import"(a) {
    const days = a.data?.days;
    if (a.data?.format !== "aocsql-web/1" || !Array.isArray(days)) throw new Error("not an aocsql browser export");
    for (const d of days) if (Number.isInteger(d.year) && Number.isInteger(d.day) && d.files) await putDay(d);
    return { ok: true, days: days.length };
  },
  async "web/clear"() { await tx("readwrite", (s) => s.clear()); return { ok: true }; },
};

async function call(path, body) {
  const [name, q] = path.split("?");
  const args = { ...Object.fromEntries(new URLSearchParams(q ?? "")), ...(body ?? {}) };
  const fn = H[name];
  if (!fn) return { ok: false, error: `${name} isn't available in the browser edition` };
  try { return await fn(args); } catch (e) { return { ok: false, error: e?.message ?? String(e) }; }
}
window.aocsqlWebResolve(call);
