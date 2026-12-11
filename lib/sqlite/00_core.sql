-- aocsql helper library · SQLite
-- Same names as lib/duckdb and lib/postgres. `ints(s)` and `pmod(a, b)` are
-- registered natively by aocsql (SQLite has no SQL-level functions);
-- `ints` returns a JSON array: SELECT value FROM json_each(ints(line)).

-- Materialized + indexed: SQLite would otherwise re-run this recursive view on
-- every iteration of a recursive CTE that joins it.
CREATE TABLE grid AS
WITH RECURSIVE chars (lineno, i, ch) AS (
    SELECT lineno, 1, substr(line, 1, 1) FROM input WHERE length(line) > 0
    UNION ALL
    SELECT chars.lineno, chars.i + 1, substr(input.line, chars.i + 1, 1)
    FROM chars JOIN input ON input.lineno = chars.lineno
    WHERE chars.i < length(input.line)
)
SELECT lineno - 1 AS r, i - 1 AS c, ch FROM chars;
CREATE INDEX grid_rc ON grid (r, c);

CREATE VIEW block_lines AS
SELECT block, lineno, line
FROM (
    SELECT
        lineno,
        line,
        sum(CASE WHEN line = '' THEN 1 ELSE 0 END) OVER (ORDER BY lineno) + 1 AS block
    FROM input
)
WHERE line <> '';

CREATE VIEW blocks AS
SELECT block, group_concat(line, char(10) ORDER BY lineno) AS text
FROM block_lines
GROUP BY block;

CREATE VIEW dirs4 (d, dr, dc, arrow) AS
VALUES (0, -1, 0, '^'), (1, 0, 1, '>'), (2, 1, 0, 'v'), (3, 0, -1, '<');

CREATE VIEW dirs8 (d, dr, dc) AS
VALUES (0, -1, 0), (1, -1, 1), (2, 0, 1), (3, 1, 1), (4, 1, 0), (5, 1, -1), (6, 0, -1), (7, -1, -1);
