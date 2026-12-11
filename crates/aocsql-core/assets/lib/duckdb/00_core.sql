-- aocsql helper library · DuckDB
-- Loaded in file-name order before every run, after `input(lineno, line)` and
-- `input_raw(content)` exist. Add your own: lib/duckdb/10_mine.sql, ...
-- The same names exist for postgres and sqlite, so portable solutions can rely on them.

-- One row per character; r and c are 0-based.
CREATE OR REPLACE VIEW grid AS
SELECT
    lineno - 1 AS r,
    generate_subscripts(chars, 1) - 1 AS c,
    unnest(chars) AS ch
FROM (SELECT lineno, string_split(line, '') AS chars FROM input);

-- Lines tagged with the blank-line separated block they belong to (1-based).
CREATE OR REPLACE VIEW block_lines AS
SELECT block, lineno, line
FROM (
    SELECT
        lineno,
        line,
        sum(CASE WHEN line = '' THEN 1 ELSE 0 END) OVER (ORDER BY lineno) + 1 AS block
    FROM input
)
WHERE line <> '';

-- Whole blocks of text.
CREATE OR REPLACE VIEW blocks AS
SELECT block, string_agg(line, chr(10) ORDER BY lineno) AS text
FROM block_lines
GROUP BY block;

-- Directions: d = 0..3 is up, right, down, left (clockwise).
CREATE OR REPLACE VIEW dirs4 AS
SELECT * FROM (VALUES (0, -1, 0, '^'), (1, 0, 1, '>'), (2, 1, 0, 'v'), (3, 0, -1, '<')) AS t (d, dr, dc, arrow);

CREATE OR REPLACE VIEW dirs8 AS
SELECT * FROM (VALUES
    (0, -1, 0), (1, -1, 1), (2, 0, 1), (3, 1, 1), (4, 1, 0), (5, 1, -1), (6, 0, -1), (7, -1, -1)
) AS t (d, dr, dc);

-- All integers in a string (with sign) as BIGINT[].
CREATE OR REPLACE MACRO ints(s) AS regexp_extract_all(s, '-?\d+')::BIGINT[];

-- Modulo that is never negative.
CREATE OR REPLACE MACRO pmod(a, b) AS ((a % b) + b) % b;
