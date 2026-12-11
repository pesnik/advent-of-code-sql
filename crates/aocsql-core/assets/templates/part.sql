-- Advent of Code {{year}} Day {{day}}: {{title}}
-- Part {{part}} · {{url}}
--
-- Tables : input(lineno, line) · input_raw(content)
-- Helpers: grid(r, c, ch) · block_lines(block, lineno, line) · blocks(block, text)
--          dirs4(d, dr, dc, arrow) · dirs8(d, dr, dc) · ints(text) · pmod(a, b)
-- Answer : first column of the first row of the LAST statement.
-- Loop   : aocsql watch {{year}} {{day}}    Debug: aocsql inspect {{year}} {{day}} -p {{part}}

WITH parsed AS (
    SELECT lineno, line
    FROM input
)

SELECT count(*) AS answer
FROM parsed;
