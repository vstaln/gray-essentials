use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use super::Panel;
use super::items::render_items;
use super::text::clip;
use super::theme::Theme;
use crate::subagents::widget::{AgentRow, AgentState, quota_note};

fn glyph(state: &AgentState, th: &Theme) -> (&'static str, Color) {
    match state {
        AgentState::Running { .. } => ("●", th.accent),
        AgentState::WaitingQuota { .. } => ("◌", th.accent_soft),
        AgentState::Queued => ("◌", th.muted),
        AgentState::Completed => ("✓", th.success),
        AgentState::Stopped => ("■", th.muted),
        AgentState::Failed { .. } => ("✗", th.error),
    }
}

fn sub_line(r: &AgentRow) -> String {
    match &r.state {
        AgentState::Running { activity } => format!("{} · {activity} · {}", r.model, r.stats),
        AgentState::WaitingQuota { reset_in } => {
            format!("{} · {} · {}", r.model, quota_note(reset_in), r.stats)
        }
        AgentState::Failed { error } => format!("{} · failed: {error}", r.model),
        _ if !r.result.is_empty() => {
            let one = r.result.lines().next().unwrap_or("");
            format!("{} · {} · {}", r.model, r.stats, one)
        }
        _ => format!("{} · {}", r.model, r.stats),
    }
}

fn modal_rect(area: ratatui::layout::Rect) -> ratatui::layout::Rect {
    use ratatui::layout::Rect;
    let w = 116
        .min(area.width.saturating_sub(4))
        .max(40.min(area.width));
    let h = area.height.saturating_sub(4).max(12.min(area.height));
    Rect::new(
        (area.width.saturating_sub(w)) / 2,
        (area.height.saturating_sub(h)) / 2,
        w,
        h,
    )
}

fn header(
    frame: &mut ratatui::Frame,
    area: ratatui::layout::Rect,
    left: Vec<Span<'static>>,
    right: &str,
    th: &Theme,
) {
    use ratatui::widgets::Paragraph;
    let lw: usize = left.iter().map(|s| s.content.chars().count()).sum();
    let pad = (area.width as usize).saturating_sub(lw + right.chars().count());
    let mut spans = left;
    spans.push(Span::raw(" ".repeat(pad)));
    spans.push(Span::styled(right.to_string(), Style::default().fg(th.dim)));
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

pub fn draw(frame: &mut ratatui::Frame, panel: &Panel, th: &Theme) {
    use ratatui::layout::Rect;
    use ratatui::widgets::{Block, Clear, Paragraph};

    let area = frame.area();
    if area.width < 30 || area.height < 10 {
        return;
    }
    let modal = modal_rect(area);
    frame.render_widget(Clear, modal);
    frame.render_widget(
        Block::default().style(Style::default().bg(th.surface)),
        modal,
    );
    let inner = Rect::new(
        modal.x + 3,
        modal.y + 1,
        modal.width.saturating_sub(6),
        modal.height.saturating_sub(2),
    );
    let w = inner.width as usize;
    let bottom = inner.y + inner.height;
    let row = |y: u16| Rect::new(inner.x, y, inner.width, 1);

    if let Some(m) = &panel.mini {
        let e = panel.mini_entry();
        let (g, gc) = e.map(|e| glyph(&e.row.state, th)).unwrap_or(("·", th.dim));
        let name = e
            .map(|e| e.row.name.clone())
            .unwrap_or_else(|| m.target.clone());
        let pos = if panel.entries.len() > 1 {
            format!(" {}/{}", panel.sel + 1, panel.entries.len())
        } else {
            String::new()
        };
        let running = e.is_some_and(Panel::running);
        let foot_rows: u16 = 5;
        let body_top = inner.y + 3;
        let body_h = bottom.saturating_sub(body_top + foot_rows) as usize;
        let lines: Vec<Line> = if m.items.is_empty() {
            if m.fallback.is_empty() {
                vec![Line::from(Span::styled(
                    if running {
                        "starting…"
                    } else {
                        "no transcript"
                    },
                    Style::default().fg(th.dim),
                ))]
            } else {
                m.fallback
                    .iter()
                    .map(|l| Line::from(Span::styled(clip(l, w), Style::default().fg(th.body))))
                    .collect()
            }
        } else {
            render_items(&m.items, w, th, panel.show_thinking, panel.hide_tools)
        };
        let max_scroll = lines.len().saturating_sub(body_h);
        let scroll = m.scroll.min(max_scroll);
        let right_hdr = if scroll > 0 {
            format!("↑ {scroll} · esc back")
        } else {
            "esc back".to_string()
        };
        let meta = e
            .map(|e| format!("  {} · {} · {}", e.row.model, e.status, e.row.stats))
            .unwrap_or_default();
        let meta_room = w.saturating_sub(
            name.chars().count() + pos.chars().count() + right_hdr.chars().count() + 4,
        );
        header(
            frame,
            row(inner.y),
            vec![
                Span::styled(format!("{g} "), Style::default().fg(gc)),
                Span::styled(
                    name,
                    Style::default().fg(th.bright).add_modifier(Modifier::BOLD),
                ),
                Span::styled(pos, Style::default().fg(th.dim)),
                Span::styled(clip(&meta, meta_room), Style::default().fg(th.muted)),
            ],
            &right_hdr,
            th,
        );
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "─".repeat(w),
                Style::default().fg(th.faint),
            ))),
            row(inner.y + 1),
        );
        let start = lines.len().saturating_sub(body_h + scroll);
        let shown: Vec<Line> = lines.into_iter().skip(start).take(body_h).collect();
        frame.render_widget(
            Paragraph::new(shown),
            Rect::new(inner.x, body_top, inner.width, body_h as u16),
        );
        let mut y = bottom.saturating_sub(foot_rows);
        let activity = match (&panel.status, e.map(|e| &e.row.state)) {
            (Some(s), _) => Line::from(Span::styled(
                clip(s, w),
                Style::default().fg(th.accent_soft),
            )),
            (None, Some(AgentState::Running { activity })) => Line::from(vec![
                Span::styled("● ", Style::default().fg(th.accent)),
                Span::styled(
                    clip(activity, w.saturating_sub(2)),
                    Style::default().fg(th.muted),
                ),
            ]),
            (None, Some(AgentState::WaitingQuota { reset_in })) => Line::from(vec![
                Span::styled("◌ ", Style::default().fg(th.accent_soft)),
                Span::styled(
                    clip(&quota_note(reset_in), w.saturating_sub(2)),
                    Style::default().fg(th.muted),
                ),
            ]),
            (None, Some(AgentState::Failed { error })) => Line::from(Span::styled(
                clip(&format!("failed: {error}"), w),
                Style::default().fg(th.error),
            )),
            _ => Line::from(""),
        };
        frame.render_widget(Paragraph::new(activity), row(y));
        y += 1;
        let box_rect = Rect::new(modal.x + 1, y, modal.width.saturating_sub(2), 3);
        frame.render_widget(
            Block::default().style(Style::default().bg(th.input)),
            box_rect,
        );
        let placeholder = if !m.managed {
            "raw gray -p worker — view only"
        } else if running {
            "steer this agent…"
        } else {
            "message to resume this agent…"
        };
        let input_line = if m.input.is_empty() {
            Line::from(vec![
                Span::styled("› ", Style::default().fg(th.accent)),
                Span::styled("█", Style::default().fg(th.body)),
                Span::styled(format!(" {placeholder}"), Style::default().fg(th.faint)),
            ])
        } else {
            let room = w.saturating_sub(3);
            let n = m.input.chars().count();
            let tail: String = m.input.chars().skip(n.saturating_sub(room)).collect();
            Line::from(vec![
                Span::styled("› ", Style::default().fg(th.accent)),
                Span::styled(tail, Style::default().fg(th.bright)),
                Span::styled("█", Style::default().fg(th.body)),
            ])
        };
        frame.render_widget(Paragraph::new(input_line), row(y + 1));
        y += 3;
        let mut hints: Vec<&str> = Vec::new();
        if panel.entries.len() > 1 {
            hints.push("tab switch");
        }
        hints.push(if panel.show_thinking {
            "ctrl+r hide thinking"
        } else {
            "ctrl+r thinking"
        });
        hints.push(if panel.hide_tools {
            "ctrl+t show tools"
        } else {
            "ctrl+t hide tools"
        });
        hints.push(if running {
            "ctrl+d stop"
        } else {
            "ctrl+o open"
        });
        let hint = hints.join(" · ");
        if y < bottom + 1 {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    clip(&hint, w),
                    Style::default().fg(th.dim),
                ))),
                row(y.min(bottom)),
            );
        }
        let _ = (th.rose, th.tool_accent, th.tool_dim);
        return;
    }

    let live = panel.entries.iter().filter(|e| Panel::running(e)).count();
    let counter = if live > 0 {
        format!("{live} running · esc")
    } else {
        "esc".to_string()
    };
    header(
        frame,
        row(inner.y),
        vec![Span::styled(
            if panel.all {
                "Agents · all sessions"
            } else {
                "Agents"
            },
            Style::default().fg(th.bright).add_modifier(Modifier::BOLD),
        )],
        &counter,
        th,
    );

    let foot_rows: u16 = 3;
    let list_top = inner.y + 2;
    let list_h = bottom.saturating_sub(list_top + foot_rows) as usize;
    let per = 3usize;
    let fit = (list_h / per).max(1);
    let start = panel.sel.saturating_sub(fit - 1);
    let mut lines: Vec<Line> = Vec::new();
    if let Some(s) = &panel.settings {
        lines.push(Line::from(Span::styled(
            "Settings for new runs",
            Style::default().fg(th.accent),
        )));
        lines.push(Line::from(""));
        for (i, (k, v)) in s.fields.iter().enumerate() {
            let sel = i == s.sel;
            let shown = if v.is_empty() && !(sel && s.editing) {
                "default".to_string()
            } else {
                v.clone()
            };
            let val_style = if sel && s.editing {
                Style::default().fg(th.bright).bg(th.input)
            } else if sel {
                Style::default().fg(th.bright)
            } else {
                Style::default().fg(th.muted)
            };
            lines.push(Line::from(vec![
                Span::styled(
                    if sel { "› " } else { "  " },
                    Style::default().fg(if sel { th.accent } else { th.dim }),
                ),
                Span::styled(
                    format!("{k:<13}"),
                    Style::default().fg(if sel { th.bright } else { th.body }),
                ),
                Span::styled(shown, val_style),
                Span::styled(
                    if sel && s.editing { "█" } else { "" },
                    Style::default().fg(th.body),
                ),
            ]));
        }
    } else if panel.entries.is_empty() {
        lines.push(Line::from(Span::styled(
            "no runs yet — gray subagents run 'task' starts one",
            Style::default().fg(th.dim),
        )));
    }
    let take = if panel.settings.is_some() { 0 } else { fit };
    for (i, e) in panel.entries.iter().enumerate().skip(start).take(take) {
        let sel = i == panel.sel;
        let (g, gc) = glyph(&e.row.state, th);
        let marker = if sel { "› " } else { "  " };
        let name_style = if sel {
            Style::default().fg(th.bright).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(th.body)
        };
        let desc_room = w.saturating_sub(e.row.name.chars().count() + 7);
        lines.push(Line::from(vec![
            Span::styled(
                marker,
                Style::default().fg(if sel { th.accent } else { th.dim }),
            ),
            Span::styled(format!("{g} "), Style::default().fg(gc)),
            Span::styled(e.row.name.clone(), name_style),
            Span::styled(
                format!("  {}", clip(&e.row.description, desc_room)),
                Style::default().fg(if sel { th.muted } else { th.dim }),
            ),
        ]));
        lines.push(Line::from(Span::styled(
            format!("    {}", clip(&sub_line(&e.row), w.saturating_sub(4))),
            Style::default().fg(th.dim),
        )));
        lines.push(Line::from(""));
    }
    frame.render_widget(
        Paragraph::new(lines),
        Rect::new(inner.x, list_top, inner.width, list_h as u16),
    );

    let y = bottom.saturating_sub(foot_rows);
    let status_line = if panel.settings.is_some() {
        Line::from("")
    } else if let Some(msg) = &panel.status {
        Line::from(Span::styled(
            clip(msg, w),
            Style::default().fg(th.accent_soft),
        ))
    } else {
        Line::from("")
    };
    frame.render_widget(Paragraph::new(status_line), row(y + 1));
    let hint = if panel.settings.is_some() {
        "↑↓ pick · enter edit · esc save and close"
    } else {
        "enter open · d stop · s settings · a all sessions · r refresh · esc close"
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            clip(hint, w),
            Style::default().fg(th.dim),
        ))),
        row(y + 2),
    );
    let _ = (th.rose, th.tool_accent, th.tool_dim);
}
