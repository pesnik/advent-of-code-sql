//! The Board: a whiteboard per day, saved as `solutions/<y>/<dd>/board.excalidraw`, the
//! standard Excalidraw file that excalidraw.com and Quiet also open. It's committed with
//! the solution, like the notes; keep the puzzle text and your input off it.

use crate::workspace::{DayId, Workspace};
use anyhow::{Context, Result, bail};
use std::path::PathBuf;

/// Pictures are stored inside the file, so allow some room, but not without bound.
pub const MAX_BYTES: usize = 25 * 1024 * 1024;

pub fn path(ws: &Workspace, day: DayId) -> PathBuf {
    ws.day_dir(day).join("board.excalidraw")
}

pub fn read(ws: &Workspace, day: DayId) -> Option<String> {
    std::fs::read_to_string(path(ws, day)).ok()
}

/// Save a scene. It must be an Excalidraw file; with nothing drawn (every element deleted)
/// the file is removed, so empty boards aren't committed. Returns whether a file remains.
pub fn write(ws: &Workspace, day: DayId, json: &str) -> Result<bool> {
    if json.len() > MAX_BYTES {
        bail!("the board is {} MB; the limit is {} MB (pictures count)", json.len() / 1_048_576, MAX_BYTES / 1_048_576);
    }
    let scene: serde_json::Value = serde_json::from_str(json).context("the board isn't valid JSON")?;
    if scene["type"] != "excalidraw" || !scene["elements"].is_array() {
        bail!("not an Excalidraw scene (expected \"type\": \"excalidraw\" and \"elements\")");
    }
    let p = path(ws, day);
    let drawn = scene["elements"].as_array().is_some_and(|e| e.iter().any(|el| el["isDeleted"] != true));
    if !drawn {
        if p.exists() {
            std::fs::remove_file(&p)?;
        }
        return Ok(false);
    }
    std::fs::create_dir_all(ws.day_dir(day))?;
    std::fs::write(&p, json)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_scenes_and_drops_empty_ones() {
        let dir = tempfile::tempdir().unwrap();
        crate::scaffold::init_workspace(dir.path()).unwrap();
        let ws = Workspace::discover(dir.path()).unwrap();
        let day = DayId::new(2024, 6).unwrap();
        let scene =
            r#"{"type":"excalidraw","version":2,"elements":[{"id":"a","type":"rectangle"}],"appState":{},"files":{}}"#;
        assert!(write(&ws, day, scene).unwrap());
        assert_eq!(read(&ws, day).as_deref(), Some(scene));
        assert!(write(&ws, day, "{}").is_err());
        assert!(write(&ws, day, "nope").is_err());
        let gone = r#"{"type":"excalidraw","elements":[{"id":"a","isDeleted":true}]}"#;
        assert!(!write(&ws, day, gone).unwrap());
        assert!(read(&ws, day).is_none());
    }
}
