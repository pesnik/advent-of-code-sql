-- Advent of Code 2024 Day 1: Historian Hysteria
-- Part 1 · https://adventofcode.com/2024/day/1
--
-- Portable: no engine-specific functions, so it runs unchanged on DuckDB,
-- PostgreSQL and SQLite. Pair the i-th smallest left with the i-th smallest right.

WITH pairs AS (
    SELECT
        cast(trim(rtrim(line, '0123456789')) AS BIGINT) AS l,
        cast(substr(line, length(rtrim(line, '0123456789')) + 1) AS BIGINT) AS r
    FROM input
),

lefts AS (
    SELECT
        l AS v,
        row_number() OVER (ORDER BY l) AS k
    FROM pairs
),

rights AS (
    SELECT
        r AS v,
        row_number() OVER (ORDER BY r) AS k
    FROM pairs
)

SELECT sum(abs(lefts.v - rights.v)) AS answer
FROM lefts
INNER JOIN rights ON lefts.k = rights.k;
