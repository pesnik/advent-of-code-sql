//! Render query results that *are* grids — `(r, c, ch)`, `(y, x)`, `(row, col, v)` —
//! as pictures. Most AoC puzzles are grids; seeing the relation as a map (and, with
//! the stepper, frame by frame) beats staring at coordinate rows.

use crate::engine::QueryResult;

const ROW_NAMES: &[&str] = &["r", "row", "y", "i"];
const COL_NAMES: &[&str] = &["c", "col", "x", "j"];
const VAL_NAMES: &[&str] = &["ch", "char", "v", "val", "value", "cell", "tile", "t", "glyph", "h"];
const MAX_SIDE: i64 = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grid {
    pub origin: (i64, i64),
    pub height: usize,
    pub width: usize,
    pub cells: Vec<Vec<char>>,
}

fn find(cols: &[String], names: &[&str]) -> Option<usize> {
    names.iter().find_map(|n| cols.iter().position(|c| c.eq_ignore_ascii_case(n)))
}

/// Interpret a result as a grid, if it has row/column coordinate columns.
pub fn as_grid(res: &QueryResult) -> Option<Grid> {
    let r = find(&res.columns, ROW_NAMES)?;
    let c = find(&res.columns, COL_NAMES)?;
    let v = find(&res.columns, VAL_NAMES);
    let mut pts = Vec::with_capacity(res.rows.len());
    for row in &res.rows {
        let y: i64 = row.get(r)?.as_deref()?.trim().parse().ok()?;
        let x: i64 = row.get(c)?.as_deref()?.trim().parse().ok()?;
        let ch = match v {
            Some(v) => row.get(v).and_then(|s| s.as_deref()).and_then(|s| s.chars().next()).unwrap_or(' '),
            None => '#',
        };
        pts.push((y, x, ch));
    }
    if pts.is_empty() {
        return None;
    }
    let (min_y, max_y) = pts.iter().fold((i64::MAX, i64::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
    let (min_x, max_x) = pts.iter().fold((i64::MAX, i64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
    if max_y - min_y >= MAX_SIDE || max_x - min_x >= MAX_SIDE {
        return None;
    }
    let (h, w) = ((max_y - min_y + 1) as usize, (max_x - min_x + 1) as usize);
    let mut cells = vec![vec!['.'; w]; h];
    for (y, x, ch) in pts {
        cells[(y - min_y) as usize][(x - min_x) as usize] = ch;
    }
    Some(Grid { origin: (min_y, min_x), height: h, width: w, cells })
}

impl Grid {
    pub fn render(&self) -> String {
        let mut s = String::with_capacity(self.height * (self.width + 1));
        for row in &self.cells {
            s.extend(row.iter());
            s.push('\n');
        }
        s
    }

    /// Same extent as `self`, every cell blank (`.`): a fixed canvas for animation frames.
    pub fn blank(&self) -> Grid {
        Grid { cells: vec![vec!['.'; self.width]; self.height], ..self.clone() }
    }

    /// Overlay another grid (e.g. one stepper frame on top of the base map).
    pub fn overlay(&mut self, top: &Grid) {
        for (dy, row) in top.cells.iter().enumerate() {
            for (dx, &ch) in row.iter().enumerate() {
                if ch == '.' {
                    continue;
                }
                let y = top.origin.0 + dy as i64 - self.origin.0;
                let x = top.origin.1 + dx as i64 - self.origin.1;
                if y >= 0 && x >= 0 && (y as usize) < self.height && (x as usize) < self.width {
                    self.cells[y as usize][x as usize] = ch;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn res(cols: &[&str], rows: &[&[&str]]) -> QueryResult {
        QueryResult {
            columns: cols.iter().map(|s| s.to_string()).collect(),
            rows: rows.iter().map(|r| r.iter().map(|v| Some(v.to_string())).collect()).collect(),
            truncated: false,
        }
    }

    #[test]
    fn renders_sparse_grid() {
        let g = as_grid(&res(&["r", "c", "ch"], &[&["0", "0", "#"], &["1", "2", "S"], &["-1", "1", "@"]])).unwrap();
        assert_eq!(g.render(), ".@.\n#..\n..S\n");
        assert_eq!(g.origin, (-1, 0));
    }

    #[test]
    fn coordinates_without_value() {
        let g = as_grid(&res(&["X", "Y"], &[&["0", "0"], &["1", "1"]])).unwrap();
        assert_eq!(g.render(), "#.\n.#\n");
    }

    #[test]
    fn not_a_grid() {
        assert!(as_grid(&res(&["a", "b"], &[&["0", "0"]])).is_none());
        assert!(as_grid(&res(&["r", "c"], &[&["x", "0"]])).is_none());
    }

    #[test]
    fn overlay_frames() {
        let mut base = as_grid(&res(&["r", "c", "ch"], &[&["0", "0", "#"], &["1", "1", "#"]])).unwrap();
        let top = as_grid(&res(&["r", "c", "ch"], &[&["1", "0", "O"]])).unwrap();
        base.overlay(&top);
        assert_eq!(base.render(), "#.\nO#\n");
    }
}
