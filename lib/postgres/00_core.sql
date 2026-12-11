-- aocsql helper library · PostgreSQL
-- Loaded before every run into the run's private schema (rolled back afterwards).
-- Same names as lib/duckdb and lib/sqlite.

-- Materialized + indexed (lives in the run's private schema, rolled back afterwards).
CREATE TABLE grid AS
SELECT input.lineno - 1 AS r, (t.ord - 1)::int AS c, t.ch
FROM input, unnest(string_to_array(input.line, NULL)) WITH ORDINALITY AS t (ch, ord);
CREATE INDEX grid_rc ON grid (r, c);
ANALYZE grid;

CREATE VIEW block_lines AS
SELECT block, lineno, line
FROM (
    SELECT
        lineno,
        line,
        sum(CASE WHEN line = '' THEN 1 ELSE 0 END) OVER (ORDER BY lineno) + 1 AS block
    FROM input
) AS b
WHERE line <> '';

CREATE VIEW blocks AS
SELECT block, string_agg(line, E'\n' ORDER BY lineno) AS text
FROM block_lines
GROUP BY block;

CREATE VIEW dirs4 AS
SELECT * FROM (VALUES (0, -1, 0, '^'), (1, 0, 1, '>'), (2, 1, 0, 'v'), (3, 0, -1, '<')) AS t (d, dr, dc, arrow);

CREATE VIEW dirs8 AS
SELECT * FROM (VALUES
    (0, -1, 0), (1, -1, 1), (2, 0, 1), (3, 1, 1), (4, 1, 0), (5, 1, -1), (6, 0, -1), (7, -1, -1)
) AS t (d, dr, dc);

CREATE FUNCTION ints(s text) RETURNS bigint[] LANGUAGE sql IMMUTABLE AS $$
    SELECT coalesce(array_agg(m[1]::bigint), '{}') FROM regexp_matches(s, '-?\d+', 'g') AS m
$$;

CREATE FUNCTION pmod(a bigint, b bigint) RETURNS bigint LANGUAGE sql IMMUTABLE AS $$
    SELECT ((a % b) + b) % b
$$;
