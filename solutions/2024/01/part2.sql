-- Advent of Code 2024 Day 1: Historian Hysteria
-- Part 2 · https://adventofcode.com/2024/day/1
--
-- Similarity score: each left number times how often it appears on the right.

WITH pairs AS (
    SELECT
        cast(trim(rtrim(line, '0123456789')) AS BIGINT) AS l,
        cast(substr(line, length(rtrim(line, '0123456789')) + 1) AS BIGINT) AS r
    FROM input
),

right_counts AS (
    SELECT
        r,
        count(*) AS n
    FROM pairs
    GROUP BY r
)

SELECT sum(pairs.l * right_counts.n) AS answer
FROM pairs
INNER JOIN right_counts ON pairs.l = right_counts.r;
