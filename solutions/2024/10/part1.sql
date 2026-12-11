-- Advent of Code 2024 Day 10: Hoof It
-- Part 1 · https://adventofcode.com/2024/day/10
--
-- A trail climbs 0 → 9 one step at a time. Score = distinct 9s reachable per trailhead.
-- `walk` is a breadth-first search as a recursive CTE; UNION (not UNION ALL) keeps one
-- row per (trailhead, cell), so it is also the set of visited states.
-- Watch it expand:  aocsql inspect 2024 10 --steps walk --grid --animate

WITH RECURSIVE cells AS (
    SELECT
        r,
        c,
        cast(ch AS INTEGER) AS h
    FROM grid
    WHERE ch BETWEEN '0' AND '9'
),

walk (r0, c0, r, c, h) AS (
    SELECT r, c, r, c, h
    FROM cells
    WHERE h = 0

    UNION

    SELECT walk.r0, walk.c0, n.r, n.c, n.h
    FROM walk
    CROSS JOIN dirs4 AS d
    INNER JOIN cells AS n
        ON n.r = walk.r + d.dr AND n.c = walk.c + d.dc AND n.h = walk.h + 1
)

SELECT count(*) AS answer
FROM walk
WHERE h = 9;
