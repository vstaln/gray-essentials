use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use super::theme::Theme;

fn expand_tabs(s: &str) -> String {
    if !s.contains('\t') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut col = 0usize;
    for ch in s.chars() {
        if ch == '\t' {
            let n = 4 - (col % 4);
            for _ in 0..n {
                out.push(' ');
            }
            col += n;
        } else {
            out.push(ch);
            if ch == '\n' {
                col = 0;
            } else {
                col += 1;
            }
        }
    }
    out
}

pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut out = Vec::new();
    for raw in text.lines() {
        let para = expand_tabs(raw);
        if para.trim().is_empty() {
            out.push(String::new());
            continue;
        }
        let mut cur = String::new();
        let mut started = false;
        let mut first_row = true;
        for word in para.split(' ') {
            let wl = word.chars().count();
            let cl = cur.chars().count();
            if cl > 0 && cl + 1 + wl > width {
                out.push(std::mem::take(&mut cur));
                started = false;
                first_row = false;
            }
            if wl > width {
                let chars: Vec<char> = word.chars().collect();
                for chunk in chars.chunks(width) {
                    if !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                    cur = chunk.iter().collect();
                }
                started = true;
                first_row = false;
                continue;
            }
            if started {
                cur.push(' ');
            }
            cur.push_str(word);
            started = started || first_row || !word.is_empty();
        }
        out.push(cur);
    }
    out
}

pub fn clip(s: &str, width: usize) -> String {
    let one = expand_tabs(s.lines().next().unwrap_or(""));
    if one.chars().count() <= width {
        return one;
    }
    let mut t: String = one.chars().take(width.saturating_sub(1)).collect();
    t.push('…');
    t
}

fn inline_spans(text: &str, base: Style, th: &Theme) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut i = 0;
    let mut buf = String::new();
    let flush = |buf: &mut String, spans: &mut Vec<Span<'static>>, style: Style| {
        if !buf.is_empty() {
            spans.push(Span::styled(std::mem::take(buf), style));
        }
    };
    while i < n {
        if chars[i] == '`'
            && let Some(rel) = chars[i + 1..].iter().position(|&c| c == '`')
            && rel > 0
        {
            flush(&mut buf, &mut spans, base);
            let code: String = chars[i + 1..i + 1 + rel].iter().collect();
            spans.push(Span::styled(
                code,
                Style::default().fg(th.accent_soft).bg(th.raised),
            ));
            i += rel + 2;
            continue;
        }
        if chars[i] == '['
            && let Some(close) = chars[i + 1..].iter().position(|&c| c == ']')
            && close > 0
            && chars.get(i + close + 2) == Some(&'(')
            && let Some(end) = chars[i + close + 3..].iter().position(|&c| c == ')')
        {
            flush(&mut buf, &mut spans, base);
            let label: String = chars[i + 1..i + 1 + close].iter().collect();
            spans.push(Span::styled(
                label.replace('`', ""),
                Style::default().fg(th.accent_soft),
            ));
            i += close + end + 4;
            continue;
        }
        if i + 1 < n && chars[i] == '*' && chars[i + 1] == '*' {
            let mut end = None;
            let mut j = i + 2;
            while j + 1 < n {
                if chars[j] == '*' && chars[j + 1] == '*' {
                    end = Some(j);
                    break;
                }
                j += 1;
            }
            if let Some(e) = end
                && e > i + 2
            {
                flush(&mut buf, &mut spans, base);
                let bold: String = chars[i + 2..e].iter().collect();
                spans.push(Span::styled(
                    bold,
                    Style::default().fg(th.bright).add_modifier(Modifier::BOLD),
                ));
                i = e + 2;
                continue;
            }
        }
        buf.push(chars[i]);
        i += 1;
    }
    flush(&mut buf, &mut spans, base);
    spans
}

fn wrap_inline(text: &str, width: usize, base: Style, th: &Theme) -> Vec<Vec<Span<'static>>> {
    let spans = inline_spans(&expand_tabs(text), base, th);
    let styled: Vec<(char, Style)> = spans
        .iter()
        .flat_map(|s| s.content.chars().map(|c| (c, s.style)))
        .collect();
    let plain: String = styled.iter().map(|(c, _)| *c).collect();
    let mut at = 0;
    wrap(&plain, width)
        .into_iter()
        .map(|line| {
            let mut row: Vec<Span<'static>> = Vec::new();
            for (i, ch) in line.chars().enumerate() {
                while i == 0 && ch != ' ' && styled.get(at).is_some_and(|(c, _)| *c == ' ') {
                    at += 1;
                }
                let style = styled.get(at).map_or(base, |(_, s)| *s);
                at += 1;
                match row.last_mut() {
                    Some(last) if last.style == style => last.content.to_mut().push(ch),
                    _ => row.push(Span::styled(ch.to_string(), style)),
                }
            }
            row
        })
        .collect()
}

fn list_item(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
        return Some(("• ".into(), rest));
    }
    let (num, rest) = line.split_once(". ")?;
    (!num.is_empty() && num.len() <= 3 && num.chars().all(|c| c.is_ascii_digit()))
        .then(|| (format!("{num}. "), rest))
}

pub fn padded_bg_line(spans: Vec<Span<'static>>, width: usize, bg: Color) -> Line<'static> {
    let used: usize = spans.iter().map(|s| s.content.chars().count()).sum();
    let mut out = spans;
    if used < width {
        out.push(Span::styled(
            " ".repeat(width - used),
            Style::default().bg(bg),
        ));
    }
    Line::from(out)
}

pub fn render_markdown(text: &str, width: usize, th: &Theme) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut in_code = false;
    let body_style = Style::default().fg(th.body);
    let code_style = Style::default().fg(th.accent_soft).bg(th.raised);
    let bar_style = Style::default().fg(th.faint).bg(th.raised);

    for raw in text.lines() {
        let trimmed = raw.trim();
        if let Some(fence) = trimmed.strip_prefix("```") {
            if !in_code {
                in_code = true;
                let lang = fence.trim();
                if !lang.is_empty() {
                    out.push(padded_bg_line(
                        vec![
                            Span::styled("│ ", bar_style),
                            Span::styled(
                                lang.to_string(),
                                Style::default().fg(th.dim).bg(th.raised),
                            ),
                        ],
                        width,
                        th.raised,
                    ));
                }
            } else {
                in_code = false;
            }
            continue;
        }
        if in_code {
            let expanded = expand_tabs(raw);
            let inner_w = width.saturating_sub(2).max(8);
            for chunk in wrap(&expanded, inner_w) {
                out.push(padded_bg_line(
                    vec![
                        Span::styled("│ ", bar_style),
                        Span::styled(chunk, code_style),
                    ],
                    width,
                    th.raised,
                ));
            }
            continue;
        }
        if trimmed.is_empty() {
            if out.last().is_some_and(|l| l.width() > 0) {
                out.push(Line::from(""));
            }
            continue;
        }
        if let Some(h) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("## "))
            .or_else(|| trimmed.strip_prefix("# "))
        {
            let h_style = Style::default().fg(th.bright).add_modifier(Modifier::BOLD);
            for l in wrap_inline(h.trim(), width, h_style, th) {
                out.push(Line::from(l));
            }
            continue;
        }
        if let Some((marker, item)) = list_item(trimmed) {
            let indent = raw.chars().take_while(|c| *c == ' ').count().min(4);
            let pad = " ".repeat(indent);
            let hang = marker.chars().count();
            let avail = width.saturating_sub(indent + hang).max(8);
            for (idx, l) in wrap_inline(item, avail, body_style, th)
                .into_iter()
                .enumerate()
            {
                let mut spans = vec![Span::raw(pad.clone())];
                if idx == 0 {
                    spans.push(Span::styled(marker.clone(), Style::default().fg(th.accent)));
                } else {
                    spans.push(Span::raw(" ".repeat(hang)));
                }
                spans.extend(l);
                out.push(Line::from(spans));
            }
            continue;
        }
        if trimmed == "---" || trimmed == "***" {
            out.push(Line::from(Span::styled(
                "─".repeat(width.min(24)),
                Style::default().fg(th.faint),
            )));
            continue;
        }
        for l in wrap_inline(raw, width, body_style, th) {
            out.push(Line::from(l));
        }
    }
    out
}
