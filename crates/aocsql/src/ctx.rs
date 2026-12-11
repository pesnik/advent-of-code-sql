//! Per-invocation context: workspace, cached engines (an embedded Postgres server is
//! started at most once per process), run history.

use anyhow::Result;
use aocsql_core::engine::{self, Engine};
use aocsql_core::history::{History, RunRecord};
use aocsql_core::meta::DayInfo;
use aocsql_core::{DayId, Workspace};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

pub struct Ctx {
    pub ws: Workspace,
    engines: RefCell<HashMap<String, Rc<dyn Engine>>>,
    versions: RefCell<HashMap<String, String>>,
    history: OnceCell<Option<History>>,
    pub record_history: bool,
}

impl Ctx {
    pub fn new(ws: Workspace, record_history: bool) -> Ctx {
        Ctx { ws, engines: RefCell::default(), versions: RefCell::default(), history: OnceCell::new(), record_history }
    }

    pub fn engine(&self, name: &str) -> Result<Rc<dyn Engine>> {
        if let Some(e) = self.engines.borrow().get(name) {
            return Ok(e.clone());
        }
        let e: Rc<dyn Engine> = Rc::from(engine::open(&self.ws, name)?);
        self.engines.borrow_mut().insert(name.to_string(), e.clone());
        Ok(e)
    }

    pub fn engine_version(&self, name: &str) -> String {
        if let Some(v) = self.versions.borrow().get(name) {
            return v.clone();
        }
        let v = self.engine(name).and_then(|e| e.version()).unwrap_or_else(|e| format!("unavailable: {e:#}"));
        self.versions.borrow_mut().insert(name.to_string(), v.clone());
        v
    }

    pub fn default_engine(&self) -> String {
        self.ws.config.default_engine.clone()
    }

    /// Engines a day's solution declares in day.toml (default: the workspace default).
    pub fn day_engines(&self, day: DayId) -> Vec<String> {
        let info = DayInfo::load(&self.ws.day_dir(day).join("day.toml")).unwrap_or_default();
        if info.engines.is_empty() { vec![self.default_engine()] } else { info.engines }
    }

    pub fn history(&self) -> Option<&History> {
        self.history.get_or_init(|| History::open(&self.ws).ok()).as_ref()
    }

    pub fn record(&self, rec: RunRecord) {
        if !self.record_history {
            return;
        }
        if let Some(h) = self.history() {
            let _ = h.record(&rec);
        }
    }
}
