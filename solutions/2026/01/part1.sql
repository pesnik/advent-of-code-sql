-- Advent of Code 2026 Day 1: Dusty Shed
-- Part 1 · https://adventofcode.com/2026/day/1
--
-- Tables : input(lineno, line) · input_raw(content)
-- Helpers: grid(r, c, ch) · block_lines(block, lineno, line) · blocks(block, text)
--          dirs4(d, dr, dc, arrow) · dirs8(d, dr, dc) · ints(text) · pmod(a, b)
-- Answer : first column of the first row of the LAST statement.
-- Loop   : aocsql watch 2026 1    Debug: aocsql inspect 2026 1 -p 1

WITH parsed AS (
    SELECT lineno, cast(line as double) as line
    FROM input
),
ordered AS (
    SELECT count(line) as occur, line AS answer
    FROM parsed
    GROUP BY line
    ORDER BY occur desc 
    LIMIT 3
)
SELECT product(answer) as answer
FROM ordered
;
