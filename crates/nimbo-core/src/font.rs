//! Original minimal 5x7 laboratory bitmap alphabet; not a general font engine.
//! Latin lowercase maps to uppercase; unsupported characters use a visible fallback.
pub(crate) mod outline;

pub const GLYPH_WIDTH: u32 = 5;
pub const GLYPH_HEIGHT: u32 = 7;
pub const ADVANCE: u32 = 6;
pub const LINE_HEIGHT: u32 = 10;

pub fn rows(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [14,17,17,31,17,17,17],
        'B' => [30,17,17,30,17,17,30],
        'C' => [14,17,16,16,16,17,14],
        'D' => [30,17,17,17,17,17,30],
        'E' => [31,16,16,30,16,16,31],
        'F' => [31,16,16,30,16,16,16],
        'G' => [14,17,16,23,17,17,15],
        'H' => [17,17,17,31,17,17,17],
        'I' => [14,4,4,4,4,4,14],
        'J' => [7,2,2,2,18,18,12],
        'K' => [17,18,20,24,20,18,17],
        'L' => [16,16,16,16,16,16,31],
        'M' => [17,27,21,21,17,17,17],
        'N' => [17,25,21,19,17,17,17],
        'O' => [14,17,17,17,17,17,14],
        'P' => [30,17,17,30,16,16,16],
        'Q' => [14,17,17,17,21,18,13],
        'R' => [30,17,17,30,20,18,17],
        'S' => [15,16,16,14,1,1,30],
        'T' => [31,4,4,4,4,4,4],
        'U' => [17,17,17,17,17,17,14],
        'V' => [17,17,17,17,17,10,4],
        'W' => [17,17,17,21,21,27,17],
        'X' => [17,17,10,4,10,17,17],
        'Y' => [17,17,10,4,4,4,4],
        'Z' => [31,1,2,4,8,16,31],
        '0' => [14,17,19,21,25,17,14],
        '1' => [4,12,4,4,4,4,14],
        '2' => [14,17,1,2,4,8,31],
        '3' => [30,1,1,14,1,1,30],
        '4' => [2,6,10,18,31,2,2],
        '5' => [31,16,16,30,1,1,30],
        '6' => [14,16,16,30,17,17,14],
        '7' => [31,1,2,4,8,8,8],
        '8' => [14,17,17,14,17,17,14],
        '9' => [14,17,17,15,1,1,14],
        ' ' => [0;7],
        '.' => [0,0,0,0,0,0,4],
        ',' => [0,0,0,0,0,4,8],
        ':' => [0,4,4,0,4,4,0],
        ';' => [0,4,4,0,4,4,8],
        '-' => [0,0,0,31,0,0,0],
        '/' => [1,2,2,4,8,8,16],
        '!' => [4,4,4,4,4,0,4],
        '?' => [14,17,1,2,4,0,4],
        '(' => [2,4,8,8,8,4,2],
        ')' => [8,4,2,2,2,4,8],
        '+' => [0,4,4,31,4,4,0],
        '\'' => [4,4,8,0,0,0,0],
        '"' => [10,10,0,0,0,0,0],
        '&' => [12,18,20,8,21,18,13],
        _ => [31,17,21,21,17,17,31],
    }
}

/// Greedy word wrap with hard breaks for words wider than the available cells.
/// Whitespace within a text node collapses; DOM br is handled by layout.
pub fn wrap(text: &str, cells: usize) -> Vec<Vec<char>> {
    if cells == 0 { return Vec::new(); }
    let mut lines = Vec::new();
    let mut line = Vec::new();
    for word in text.split_whitespace() {
        let count = word.chars().count();
        if !line.is_empty() {
            if line.len().saturating_add(1).saturating_add(count) > cells {
                lines.push(std::mem::take(&mut line));
            } else {
                line.push(' ');
            }
        }
        for ch in word.chars() {
            if line.len() == cells { lines.push(std::mem::take(&mut line)); }
            line.push(ch);
        }
    }
    if !line.is_empty() { lines.push(line); }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn distinct_glyphs_and_visible_fallback() {
        assert_ne!(rows('A'),rows('B'));
        assert_eq!(rows('a'),rows('A'));
        assert_eq!(rows(' '),[0;7]);
        assert_ne!(rows('界'),rows(' '));
        assert!(rows('A').iter().all(|r| *r <= 31));
    }
    #[test] fn wraps_words_and_collapses_spaces() {
        assert_eq!(wrap("one   two three",7),vec!["one two".chars().collect::<Vec<_>>(),"three".chars().collect()]);
    }
    #[test] fn breaks_long_words_without_losing_chars() {
        assert_eq!(wrap("abcde",2),vec![vec!['a','b'],vec!['c','d'],vec!['e']]);
    }
    #[test] fn handles_empty_and_zero_width() {
        assert!(wrap("abc",0).is_empty());
        assert!(wrap(" \n ",5).is_empty());
    }
    #[test] fn counts_unicode_scalars_not_bytes() {
        assert_eq!(wrap("é界a",2),vec![vec!['é','界'],vec!['a']]);
    }
}
