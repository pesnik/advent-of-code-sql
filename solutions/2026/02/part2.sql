-- Advent of Code 2026 Day 2: Fulminating Farmland
-- Part 2 · https://adventofcode.com/2026/day/2
--
-- Tables : input(lineno, line) · input_raw(content)
-- Helpers: grid(r, c, ch) · block_lines(block, lineno, line) · blocks(block, text)
--          dirs4(d, dr, dc, arrow) · dirs8(d, dr, dc) · ints(text) · pmod(a, b)
-- Answer : first column of the first row of the LAST statement.
-- Loop   : aocsql watch 2026 2    Debug: aocsql inspect 2026 2 -p 2

WITH parsed AS (
    SELECT 
        lineno, 
        line, 
        1 as r,
        2 as o,
        3 as y,
        4 as g,
        5 as b,
        6 as v,
        string_split(line, '') as chars,
        -- string_split('roygbvroygbvroygbv', '') as chars,
        list_reduce(chars, lambda acc, x: 
            case 
                when x = 'r' then [acc[1] + 1, acc[2], acc[3], acc[4], acc[5], acc[6]]
                -- [acc[1], acc[2], acc[3], acc[4], acc[5], acc[6]]
                when x = 'o' then [acc[1], acc[2] + 1, acc[3], acc[4], acc[5], acc[6]]
                when x = 'y' then [acc[1], acc[2], acc[3] + 1, acc[4], acc[5], acc[6]]
                when x = 'g' then [acc[1], acc[2], acc[3], acc[4] + 1, acc[5], acc[6]]
                when x = 'b' then [acc[1], acc[2], acc[3], acc[4], acc[5] + 1, acc[6]]
                when x = 'v' then [acc[1], acc[2], acc[3], acc[4], acc[5], acc[6] + 1]
            end, [0, 0, 0, 0, 0, 0]) as map,
            [map[1], map[6], map[5], map[4], map[3], map[2]] as set
    FROM input
),
init AS (
    SELECT
        -- line,
        concat(
            repeat('r', set[1]), 
            repeat('v', set[2]), 
            repeat('b', set[3]), 
            repeat('g', set[4]), 
            repeat('y', set[5]), 
            repeat('o', set[6])
        ) result,
        -- array_to_string(list_transform(list_sort(list_transform(string_split(line, ''), lambda x: case 
            -- when x = 'r' then 0
            -- when x = 'o' then 1
            -- when x = 'y' then 2
            -- when x = 'g' then 3
            -- when x = 'b' then 4
            -- when x = 'v' then 5
        -- end)), lambda x: case
            -- when x = '0' then 'r'
            -- when x = '1' then 'o'
            -- when x = '2' then 'y'
            -- when x = '3' then 'g'
            -- when x = '4' then 'b'
            -- when x = '5' then 'v'
         -- end), '')
             list_reduce(set, lambda acc, x, i: case when x = 0 then acc else [acc[1] + multiply(6, x - 1) + (
   
        case when acc[2] = 1 then (8 - i - 1) else ((6 - acc[2] + 1) + (8 - i - 1)) end
        
        ), (8 - i)] end, [0, 1]) as answer
    FROM parsed
)
SELECT 
    -- *,
    -- set,
    -- line,
    answer[1]
FROM init;
