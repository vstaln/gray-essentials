pub(super) fn clamp(text: &str, pos: usize) -> usize {
    let mut p = pos.min(text.len());
    while p < text.len() && !text.is_char_boundary(p) {
        p += 1;
    }
    p
}

pub fn line_start(text: &str, cur: usize) -> usize {
    let cur = clamp(text, cur);
    text[..cur].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

pub fn line_end(text: &str, cur: usize) -> usize {
    let cur = clamp(text, cur);
    text[cur..]
        .find('\n')
        .map(|i| i + cur)
        .unwrap_or(text.len())
}

pub(super) fn next_boundary(text: &str, pos: usize) -> usize {
    if pos >= text.len() {
        return text.len();
    }
    let mut n = pos + 1;
    while n < text.len() && !text.is_char_boundary(n) {
        n += 1;
    }
    n.min(text.len())
}

pub(super) fn prev_boundary(text: &str, pos: usize) -> usize {
    if pos == 0 {
        return 0;
    }
    let mut n = pos - 1;
    while n > 0 && !text.is_char_boundary(n) {
        n -= 1;
    }
    n
}

fn class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

fn char_at(text: &str, pos: usize) -> Option<char> {
    text.get(pos..).and_then(|s| s.chars().next())
}

pub(super) fn next_start(text: &str, pos: usize) -> usize {
    let len = text.len();
    let mut p = clamp(text, pos);
    if let Some(ch) = char_at(text, p) {
        let cls = class(ch);
        if cls != 0 {
            while p < len && char_at(text, p).is_some_and(|c| class(c) == cls) {
                p = next_boundary(text, p);
            }
        }
    }
    while p < len && char_at(text, p).is_some_and(|c| class(c) == 0) {
        p = next_boundary(text, p);
    }
    p
}

pub(super) fn prev_start(text: &str, pos: usize) -> usize {
    if pos == 0 {
        return 0;
    }
    let mut p = clamp(text, pos);
    while p > 0 {
        p = prev_boundary(text, p);
        if char_at(text, p).is_some_and(|c| class(c) != 0) {
            break;
        }
    }
    let Some(ch) = char_at(text, p) else {
        return p;
    };
    let cls = class(ch);
    if cls == 0 {
        return p;
    }
    while p > 0 {
        let q = prev_boundary(text, p);
        if char_at(text, q).is_some_and(|c| class(c) == cls) {
            p = q;
        } else {
            break;
        }
    }
    p
}

pub(super) fn word_end_pos(text: &str, pos: usize) -> usize {
    let len = text.len();
    if pos >= len {
        return len;
    }
    let mut p = next_boundary(text, pos);
    while p < len && char_at(text, p).is_some_and(|c| class(c) == 0) {
        p = next_boundary(text, p);
    }
    if p >= len {
        return len;
    }
    let cls = char_at(text, p).map(class).unwrap_or(1);
    while p < len && char_at(text, p).is_some_and(|c| class(c) == cls) {
        p = next_boundary(text, p);
    }
    prev_boundary(text, p)
}

pub(super) fn first_nonblank(text: &str, cur: usize) -> usize {
    let bol = line_start(text, cur);
    let eol = line_end(text, cur);
    let mut p = bol;
    while p < eol {
        let Some(ch) = text[p..].chars().next() else {
            break;
        };
        if !ch.is_whitespace() {
            break;
        }
        p += ch.len_utf8();
    }
    p
}

pub(super) fn move_left(text: &str, cur: usize, n: usize) -> usize {
    let mut p = cur;
    for _ in 0..n {
        if p <= line_start(text, p) {
            break;
        }
        p = prev_boundary(text, p);
    }
    p
}

pub(super) fn move_right(text: &str, cur: usize, n: usize) -> usize {
    let mut p = cur;
    for _ in 0..n {
        if p >= line_end(text, p) {
            break;
        }
        p = next_boundary(text, p);
    }
    p
}

pub(super) fn move_word_start(text: &str, cur: usize, n: usize) -> usize {
    let mut p = cur;
    for _ in 0..n {
        p = next_start(text, p);
    }
    p
}

pub(super) fn move_word_back(text: &str, cur: usize, n: usize) -> usize {
    let mut p = cur;
    for _ in 0..n {
        p = prev_start(text, p);
    }
    p
}

pub(super) fn move_word_end(text: &str, cur: usize, n: usize) -> usize {
    let mut p = cur;
    for _ in 0..n {
        p = word_end_pos(text, p);
    }
    p
}

fn display_col(text: &str, bol: usize, pos: usize) -> usize {
    text[bol..pos].chars().count()
}

pub(super) fn move_up(text: &str, cur: usize) -> usize {
    let bol = line_start(text, cur);
    if bol == 0 {
        return 0;
    }
    let target = display_col(text, bol, cur);
    let prev_eol = bol - 1;
    let prev_bol = line_start(text, prev_eol);
    col_on_line(text, prev_bol, prev_eol, target)
}

pub(super) fn move_down(text: &str, cur: usize) -> usize {
    let eol = line_end(text, cur);
    if eol >= text.len() {
        return eol;
    }
    let bol = line_start(text, cur);
    let target = display_col(text, bol, cur);
    let next_bol = eol + 1;
    let next_eol = line_end(text, next_bol);
    col_on_line(text, next_bol, next_eol, target)
}

fn col_on_line(text: &str, bol: usize, eol: usize, target: usize) -> usize {
    let mut chars = 0usize;
    let mut p = bol;
    while p < eol && chars < target {
        p = next_boundary(text, p);
        chars += 1;
    }
    p.min(eol)
}
