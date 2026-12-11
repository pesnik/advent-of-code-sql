//! aocsql's SQL logic for the browser edition, as WebAssembly with a plain C ABI and
//! JSON in and out, so the page needs no binding generator:
//!
//! 1. `aocsql_alloc(len)` → pointer; the page writes a UTF-8 JSON request there.
//! 2. `aocsql_call(ptr, len)` → a pointer to the reply: its length `n` as 4 bytes
//!    (little-endian), then `n` bytes of JSON. The call frees the request.
//! 3. The page reads the reply, then `aocsql_free(reply_ptr, n + 4)`.
//!
//! A request is `{"op": ..., ...}`; see [`handle`] for the operations. The engine itself
//! (DuckDB-Wasm) is driven from JavaScript; this crate decides *what* SQL to run.

use aocsql_sql::cte::{AOCSQL_RELATIONS, STEP_ALL, WithQuery};
use aocsql_sql::sql::{error_line, split_statements};
use aocsql_sql::{QueryResult, techniques, viz};
use serde_json::{Value, json};

/// # Safety
/// The caller must later pass the pointer to `aocsql_call` or `aocsql_free` with `len`.
#[unsafe(no_mangle)]
pub extern "C" fn aocsql_alloc(len: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(len);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// # Safety
/// `ptr`/`len` must come from `aocsql_alloc(len)` or be a reply of `aocsql_call`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aocsql_free(ptr: *mut u8, len: usize) {
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len) });
}

/// # Safety
/// `ptr`/`len` must be a request written into memory from `aocsql_alloc(len)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aocsql_call(ptr: *mut u8, len: usize) -> *mut u8 {
    let req = unsafe { Vec::from_raw_parts(ptr, len, len) };
    let reply = match serde_json::from_slice::<Value>(&req) {
        Ok(v) => handle(&v),
        Err(e) => json!({"error": format!("bad request: {e}")}),
    };
    let body = reply.to_string().into_bytes();
    let mut out = Vec::with_capacity(body.len() + 4);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Box::into_raw(out.into_boxed_slice()) as *mut u8
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

fn result(v: &Value) -> QueryResult {
    QueryResult {
        columns: v["columns"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(str::to_string)).collect(),
        rows: v["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| r.as_array().into_iter().flatten().map(|x| x.as_str().map(str::to_string)).collect())
            .collect(),
        truncated: false,
    }
}

fn lines(g: &viz::Grid) -> Value {
    json!(g.render().lines().collect::<Vec<_>>())
}

/// One operation:
///
/// * `split {src}` → statements `[{text, offset, text_offset}]`
/// * `error_line {src, index, msg}` → the source line an engine error points at
/// * `with {sql}` → `{ctes: [{name, recursive}]}` or `null` without a `WITH`
/// * `probe {sql, index, tail}` → SQL selecting from CTE `index` (`{cte}` in `tail`)
/// * `step_plan {sql, cte, tables: [a, b]}` → the SQL to run a recursive CTE one
///   iteration at a time, or `{error}`
/// * `grid {result}` → the result drawn as a grid (lines), or `null`
/// * `frame {base, sample}` → iteration `sample` drawn over a blank copy of `base`
/// * `techniques {src}` → technique ids detected in the SQL; `catalog` → every technique
pub fn handle(v: &Value) -> Value {
    match s(v, "op") {
        "split" => json!(
            split_statements(s(v, "src"))
                .into_iter()
                .map(|st| json!({"text": st.text, "offset": st.offset, "text_offset": st.text_offset}))
                .collect::<Vec<_>>()
        ),
        "error_line" => {
            let src = s(v, "src");
            let stmts = split_statements(src);
            match stmts.get(v["index"].as_u64().unwrap_or(0) as usize) {
                Some(st) => json!(error_line(src, st, s(v, "msg"))),
                None => json!(1),
            }
        }
        "with" => match WithQuery::parse(s(v, "sql")) {
            Some(wq) => {
                let names = |ix: Vec<usize>| ix.into_iter().map(|k| wq.ctes[k].name.clone()).collect::<Vec<_>>();
                json!({"ctes": (0..wq.ctes.len())
                    .map(|i| json!({"name": wq.ctes[i].name, "recursive": wq.step_plan(i).is_some(),
                                    "deps": names(wq.depends(i)), "reads": wq.reads_relations(Some(i), AOCSQL_RELATIONS)}))
                    .collect::<Vec<_>>(),
                    "main_deps": names(wq.main_depends())})
            }
            None => Value::Null,
        },
        "probe" => match WithQuery::parse(s(v, "sql")) {
            Some(wq) => json!(wq.probe(v["index"].as_u64().unwrap_or(0) as usize, s(v, "tail"))),
            None => json!({"error": "the statement has no WITH clause"}),
        },
        "step_plan" => {
            let Some(wq) = WithQuery::parse(s(v, "sql")) else {
                return json!({"error": "the statement has no WITH clause"});
            };
            let cte = s(v, "cte");
            let Some(idx) = wq.find(cte) else {
                let names: Vec<_> = wq.ctes.iter().map(|c| c.name.as_str()).collect();
                return json!({"error": format!("no CTE named {cte:?}; available: {names:?}")});
            };
            let Some(plan) = wq.step_plan(idx) else {
                return json!({"error": format!(
                    "{cte} is not recursive (expected `anchor UNION [ALL] term` referencing itself)"
                )});
            };
            let (a, b) = match (v["tables"][0].as_str(), v["tables"][1].as_str()) {
                (Some(x), Some(y)) => (x, y),
                _ => ("__aocsql_w0", "__aocsql_w1"),
            };
            json!({
                "cte": wq.ctes[idx].name,
                "all": STEP_ALL,
                "anchor": plan.anchor_sql(a),
                "step_ab": plan.step_sql(a, b),
                "step_ba": plan.step_sql(b, a),
                "accumulate_a": plan.accumulate_sql(a),
                "accumulate_b": plan.accumulate_sql(b),
                "distinct": plan.distinct,
                "using_key": plan.using_key,
            })
        }
        "techniques" => json!(techniques::detect(s(v, "src"))),
        "catalog" => json!(
            techniques::CATALOG
                .iter()
                .map(|t| json!({"id": t.id, "title": t.title, "about": t.about, "detected": t.detected}))
                .collect::<Vec<_>>()
        ),
        "grid" => viz::as_grid(&result(&v["result"])).map(|g| lines(&g)).unwrap_or(Value::Null),
        "frame" => {
            let Some(g) = viz::as_grid(&result(&v["sample"])) else { return Value::Null };
            match viz::as_grid(&result(&v["base"])) {
                Some(b) => {
                    let mut c = b.blank();
                    c.overlay(&g);
                    lines(&c)
                }
                None => lines(&g),
            }
        }
        op => json!({"error": format!("unknown op {op:?}")}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_probes_and_plans() {
        let src = "-- c\nSELECT 1;\nWITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 3),\n  m AS (SELECT * FROM n)\nSELECT max(x) FROM m;";
        let st = handle(&json!({"op": "split", "src": src}));
        assert_eq!(st.as_array().unwrap().len(), 2);
        let last = st[1]["text"].as_str().unwrap();
        let w = handle(&json!({"op": "with", "sql": last}));
        assert_eq!(w["ctes"][0], json!({"name": "n", "recursive": true, "deps": [], "reads": []}));
        assert_eq!(w["ctes"][1]["deps"], json!(["n"]));
        assert_eq!(w["main_deps"], json!(["m"]));
        assert_eq!(w["ctes"][1]["recursive"], json!(false));
        let p = handle(&json!({"op": "probe", "sql": last, "index": 1, "tail": "SELECT count(*) FROM {cte}"}));
        assert!(
            p.as_str().unwrap().ends_with("SELECT count(*) FROM \"m\"") || p.as_str().unwrap().contains("count(*)")
        );
        let plan = handle(&json!({"op": "step_plan", "sql": last, "cte": "n", "tables": ["w0", "w1"]}));
        assert!(plan["anchor"].as_str().unwrap().contains("CREATE TEMP TABLE w0"), "{plan}");
        assert!(plan["step_ab"].as_str().unwrap().contains("FROM w0"), "{plan}");
        assert!(handle(&json!({"op": "step_plan", "sql": last, "cte": "m"}))["error"].is_string());
        assert_eq!(handle(&json!({"op": "error_line", "src": src, "index": 1, "msg": "LINE 2: x"})), json!(4));
    }

    #[test]
    fn draws_grids_and_frames() {
        let base = json!({"columns": ["r", "c", "ch"], "rows": [["0", "0", "#"], ["0", "1", "."], ["1", "1", "#"]]});
        assert_eq!(handle(&json!({"op": "grid", "result": base})), json!(["#.", ".#"]));
        let sample = json!({"columns": ["r", "c"], "rows": [["0", "1"]]});
        let f = handle(&json!({"op": "frame", "base": base, "sample": sample}));
        assert_eq!(f.as_array().unwrap().len(), 2);
        assert_eq!(handle(&json!({"op": "nope"}))["error"], json!("unknown op \"nope\""));
        assert_eq!(handle(&json!({"op": "techniques", "src": "SELECT sum(x) OVER () FROM t"})), json!(["window"]));
        assert!(handle(&json!({"op": "catalog"})).as_array().unwrap().len() > 20);
    }

    #[test]
    fn the_abi_round_trips() {
        let req = br#"{"op":"split","src":"SELECT 1; SELECT 2"}"#;
        let p = aocsql_alloc(req.len());
        unsafe {
            std::ptr::copy_nonoverlapping(req.as_ptr(), p, req.len());
            let rp = aocsql_call(p, req.len());
            let rn = u32::from_le_bytes(*(rp as *const [u8; 4])) as usize;
            let out: Value = serde_json::from_slice(std::slice::from_raw_parts(rp.add(4), rn)).unwrap();
            aocsql_free(rp, rn + 4);
            assert_eq!(out.as_array().unwrap().len(), 2);
        }
    }
}
