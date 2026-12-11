-- Advent of Code 2024 Day 10: Hoof It
-- Part 2 · https://adventofcode.com/2024/day/10
--
-- Rating = number of distinct trails. Same search with UNION ALL: every path keeps
-- its own row, so counting rows that reach height 9 counts trails.

WITH RECURSIVE cells AS (
    SELECT
        r,
        c,
        cast(ch AS INTEGER) AS h
    FROM grid
    WHERE ch BETWEEN '0' AND '9'
),

walk (r, c, h) AS (
    SELECT r, c, h
    FROM cells
    WHERE h = 0

    UNION ALL

    SELECT n.r, n.c, n.h
    FROM walk
    CROSS JOIN dirs4 AS d
    INNER JOIN cells AS n
        ON n.r = walk.r + d.dr AND n.c = walk.c + d.dc AND n.h = walk.h + 1
)

SELECT count(*) AS answer
FROM walk
WHERE h = 9;
