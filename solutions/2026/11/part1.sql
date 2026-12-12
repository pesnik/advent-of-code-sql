-- Advent of Code 2026 Day 11: Sprawling Warehouse
-- Part 1 · https://adventofcode.com/2026/day/11
--
-- Tables : input(lineno, line) · input_raw(content)
-- Helpers: grid(r, c, ch) · block_lines(block, lineno, line) · blocks(block, text)
--          dirs4(d, dr, dc, arrow) · dirs8(d, dr, dc) · ints(text) · pmod(a, b)
-- Answer : first column of the first row of the LAST statement.
-- Loop   : aocsql watch 2026 11    Debug: aocsql inspect 2026 11 -p 1

WITH parsed AS (
    SELECT lineno, line
    FROM input
)

SELECT count(*) AS answer
FROM parsed;
