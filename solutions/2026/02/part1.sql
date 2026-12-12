-- Advent of Code 2026 Day 2: Fulminating Farmland
-- Part 1 · https://adventofcode.com/2026/day/2
--
-- Tables : input(lineno, line) · input_raw(content)
-- Helpers: grid(r, c, ch) · block_lines(block, lineno, line) · blocks(block, text)
--          dirs4(d, dr, dc, arrow) · dirs8(d, dr, dc) · ints(text) · pmod(a, b)
-- Answer : first column of the first row of the LAST statement.
-- Loop   : aocsql watch 2026 2    Debug: aocsql inspect 2026 2 -p 1

WITH parsed AS (
    SELECT lineno, line
    FROM input
),
init AS (
    SELECT
        0 as r,
        1 as o,
        2 as y,
        3 as g,
        4 as b,
        5 as v,
        0 as block_flag,
        1 as block_id,
        0 as distance,
        'r' as curr_char,
        string_split(line, '') as chars
        -- string_split('obbvb', '') as chars        
      FROM parsed
),
resultset as (
    select list_reduce(chars, lambda acc, curr: 
        case 
            when curr = 'b' then 
            case 
                when acc[2] < "b"::integer then [acc[1] + ("b"::integer - acc[2]), "b"::integer]
                else [acc[1] + ((6 - acc[2]) + "b"::integer), "b"::integer]
            end
            when curr = 'r' then 
            case 
                when acc[2] < "r"::integer then [acc[1] + ("r"::integer - acc[2]), "r"::integer]
                else [acc[1] + ((6 - acc[2]) + "r"::integer), "r"::integer]
            end
            when curr = 'o' then 
            case 
                when acc[2] < "o"::integer then [acc[1] + ("o"::integer - acc[2]), "o"::integer]
                else [acc[1] + ((6 - acc[2]) + "o"::integer), "o"::integer]
            end
            when curr = 'y' then 
            case 
                when acc[2] < "y"::integer then [acc[1] + ("y"::integer - acc[2]), "y"::integer]
                else [acc[1] + ((6 - acc[2]) + "y"::integer), "y"::integer]
            end
            when curr = 'g' then 
            case 
                when acc[2] < "g"::integer then [acc[1] + ("g"::integer - acc[2]), "g"::integer]
                else [acc[1] + ((6 - acc[2]) + "g"::integer), "g"::integer]
            end
            when curr = 'v' then 
            case 
                when acc[2] < "v"::integer then [acc[1] + ("v"::integer - acc[2]), "v"::integer]
                else [acc[1] + ((6 - acc[2]) + "v"::integer), "v"::integer]
            end
        end,
        [0, "r"::integer]) as foo
    from init
)
SELECT foo[1] as ans from resultset;