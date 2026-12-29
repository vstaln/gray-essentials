use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::text::{clip, padded_bg_line, render_markdown, wrap};
use super::theme::Theme;
use super::transcript::Item;

fn pretty_tool(name: &str) -> String {
    let mut c = name.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn strip_kit(cmd: &str) -> String {
    let mut out = cmd
        .trim()
        .strip_prefix("kit ")
        .unwrap_or(cmd.trim())
        .to_string();
    for sep in ["; ", "&& ", "|| ", "| "] {
        out = out.replace(&format!("{sep}kit "), sep);
    }
    out
}

fn strip_cd(cmd: &str) -> &str {
    let mut cur = cmd.trim();
    while cur.starts_with("cd ") {
        let Some(end) = cur.find([';', '&']) else {
            break;
        };
        let rest = cur[end..].trim_start_matches([';', '&', ' ']);
        if rest.is_empty() {
            break;
        }
        cur = rest;
    }
    cur
}

fn format_tool_label(name: &str, summary: &str) -> (String, String) {
    let lower = name.to_ascii_lowercase();
    if lower != "bash" && lower != "shell" {
        return (pretty_tool(name), clip(summary, 200));
    }
    let first = summary
        .lines()
        .map(strip_cd)
        .find(|l| !l.is_empty() && !(l.starts_with("cd ") && summary.trim().contains('\n')))
        .unwrap_or("");
    let clean = strip_kit(first);
    let head = clean.split_whitespace().next().unwrap_or("");
    let rest = clean.strip_prefix(head).unwrap_or("").trim();
    let first_cmd = clean.split([';', '|', '&']).next().unwrap_or("");
    if head == "cat"
        && let Some((_, dest)) = first_cmd.split_once('>')
    {
        let dest = dest
            .trim_start_matches('>')
            .split("<<")
            .next()
            .unwrap_or("");
        return ("Wrote".into(), dest.trim().to_string());
    }
    if head == "sed" && first_cmd.split_whitespace().any(|a| a.starts_with("-i")) {
        return ("Edited".into(), rest.to_string());
    }
    match head {
        "cat" | "head" | "tail" | "nl" | "sed" => ("Viewed".into(), rest.to_string()),
        "rg" | "grep" | "ag" => ("Searched".into(), rest.to_string()),
        "ls" | "find" | "fd" | "tree" => ("Listed".into(), rest.to_string()),
        "git" => ("Git".into(), rest.to_string()),
        _ => match clean.split_once("<<") {
            Some((before, _)) => (
                "Ran".into(),
                format!("{} script", before.trim_end_matches([' ', '-'])),
            ),
            None => ("Ran".into(), clean),
        },
    }
}

fn thinking_heading(text: &str) -> (Option<String>, &str) {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("**")
        && let Some(end) = rest.find("**")
    {
        let title = rest[..end].trim();
        if !title.is_empty() && !title.contains('\n') {
            let body = rest[end + 2..].trim_start_matches(['\r', '\n', ' ']);
            return (Some(title.to_string()), body);
        }
    }
    (None, trimmed)
}

pub fn render_items(
    items: &[Item],
    width: usize,
    th: &Theme,
    show_thinking: bool,
    hide_tools: bool,
) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut hidden_ok = 0usize;

    let flush_hidden = |hidden_ok: &mut usize, out: &mut Vec<Line<'static>>| {
        if *hidden_ok > 0 {
            let label = if *hidden_ok == 1 {
                "  ✓ 1 tool".to_string()
            } else {
                format!("  ✓ {} tools", *hidden_ok)
            };
            out.push(Line::from(Span::styled(label, Style::default().fg(th.dim))));
            *hidden_ok = 0;
        }
    };

    for (idx, it) in items.iter().enumerate() {
        let next_is_tool = matches!(items.get(idx + 1), Some(Item::Tool { .. }));
        match it {
            Item::User(t) => {
                flush_hidden(&mut hidden_ok, &mut out);
                if out.last().is_some_and(|l| l.width() > 0) {
                    out.push(Line::from(""));
                }
                let lines = wrap(t, width.saturating_sub(3));
                let shown = lines.len().min(8);
                let bar = Style::default().fg(th.accent).bg(th.raised);
                let txt = Style::default().fg(th.bright).bg(th.raised);
                for l in lines.iter().take(shown) {
                    out.push(padded_bg_line(
                        vec![Span::styled("▎ ", bar), Span::styled(l.clone(), txt)],
                        width,
                        th.raised,
                    ));
                }
                if lines.len() > shown {
                    out.push(padded_bg_line(
                        vec![
                            Span::styled("▎ ", bar),
                            Span::styled(
                                format!("… {} more lines", lines.len() - shown),
                                Style::default().fg(th.dim).bg(th.raised),
                            ),
                        ],
                        width,
                        th.raised,
                    ));
                }
                out.push(Line::from(""));
            }
            Item::Thinking(t) => {
                flush_hidden(&mut hidden_ok, &mut out);
                let (title, body) = thinking_heading(t);
                let head = match &title {
                    Some(h) => format!("Thought: {h}"),
                    None => "Thought".to_string(),
                };
                out.push(Line::from(Span::styled(
                    clip(&head, width),
                    Style::default().fg(th.dim).add_modifier(Modifier::ITALIC),
                )));
                if show_thinking && !body.is_empty() {
                    let style = Style::default().fg(th.dim).add_modifier(Modifier::ITALIC);
                    for l in wrap(body, width.saturating_sub(2)) {
                        out.push(Line::from(vec![
                            Span::styled("│ ", Style::default().fg(th.faint)),
                            Span::styled(l, style),
                        ]));
                    }
                    out.push(Line::from(""));
                }
            }
            Item::Text(t) => {
                flush_hidden(&mut hidden_ok, &mut out);
                if out.last().is_some_and(|l| l.width() > 0) {
                    out.push(Line::from(""));
                }
                out.extend(render_markdown(t, width, th));
                out.push(Line::from(""));
            }
            Item::Tool {
                name,
                summary,
                result,
                ..
            } => {
                let is_ok = matches!(result, Some((_, false)));
                if hide_tools && is_ok {
                    hidden_ok += 1;
                    continue;
                }
                flush_hidden(&mut hidden_ok, &mut out);
                let (dot, dot_col) = match result {
                    None => ("◌ ", th.accent_soft),
                    Some((_, false)) => ("✓ ", th.success),
                    Some((_, true)) => ("✗ ", th.error),
                };
                let (label, arg) = format_tool_label(name, summary);
                let room = width.saturating_sub(label.chars().count() + 3);
                let mut spans = vec![
                    Span::styled(dot, Style::default().fg(dot_col)),
                    Span::styled(
                        label,
                        Style::default().fg(th.muted).add_modifier(Modifier::BOLD),
                    ),
                ];
                if !arg.is_empty() && room > 2 {
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(
                        clip(&arg, room),
                        Style::default().fg(th.tool_command),
                    ));
                }
                out.push(Line::from(spans));
                if let Some((text, true)) = result {
                    let err_lines: Vec<&str> = text
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .take(4)
                        .collect();
                    for l in err_lines {
                        out.push(Line::from(vec![
                            Span::styled("  │ ", Style::default().fg(th.error)),
                            Span::styled(
                                clip(l, width.saturating_sub(4)),
                                Style::default().fg(th.error),
                            ),
                        ]));
                    }
                }
                if !next_is_tool {
                    out.push(Line::from(""));
                }
            }
        }
    }
    flush_hidden(&mut hidden_ok, &mut out);
    while out.last().is_some_and(|l| l.width() == 0) {
        out.pop();
    }
    out
}
