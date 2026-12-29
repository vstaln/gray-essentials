mod draw;
mod items;
mod text;
mod theme;
mod transcript;

use anyhow::Result;
use serde_json::json;
use std::io::IsTerminal as _;
use std::time::{Duration, Instant};

use super::chat::chat;
use super::entries::{Entry, collect_entries, menu_order, menu_target};
use super::menu::menu;
use super::procs::owner_session;
use super::settings::settings;
use super::supervisor::backend;
use super::widget::AgentState;
use crate::paths;
use draw::draw;
use theme::theme;
use transcript::{Item, parse_session, session_path};

struct Mini {
    target: String,
    session: String,
    managed: bool,
    input: String,
    scroll: usize,
    items: Vec<Item>,
    fallback: Vec<String>,
    stamp: Option<(u64, std::time::SystemTime)>,
    checked: Instant,
}

struct Panel {
    entries: Vec<Entry>,
    all: bool,
    sel: usize,
    status: Option<String>,
    confirming: Option<String>,
    mini: Option<Mini>,
    settings: Option<Settings>,
    show_thinking: bool,
    hide_tools: bool,
}

struct Settings {
    fields: Vec<(String, String)>,
    sel: usize,
    editing: bool,
}

fn load_settings() -> Settings {
    let v = settings(None, None, None, None).unwrap_or_else(|_| json!({}));
    let get = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let cap = v["max_running"]
        .as_u64()
        .map(|n| n.to_string())
        .unwrap_or_default();
    Settings {
        fields: vec![
            ("model".into(), get("model")),
            ("effort".into(), get("effort")),
            ("context".into(), get("context")),
            ("max_running".into(), cap),
        ],
        sel: 0,
        editing: false,
    }
}

impl Panel {
    fn load() -> Self {
        let mut p = Panel {
            entries: Vec::new(),
            all: false,
            sel: 0,
            status: None,
            confirming: None,
            mini: None,
            settings: None,
            show_thinking: false,
            hide_tools: false,
        };
        p.reload();
        p
    }

    fn reload(&mut self) {
        match collect_entries(true, self.all) {
            Ok(e) => self.entries = menu_order(e),
            Err(e) => self.status = Some(format!("entries failed: {e}")),
        }
        if let Some(m) = &self.mini
            && let Some(i) = self.entries.iter().position(|e| e.target == m.target)
        {
            self.sel = i;
        }
        if self.sel >= self.entries.len() {
            self.sel = self.entries.len().saturating_sub(1);
        }
        if let Some(m) = &mut self.mini
            && m.session.is_empty()
            && let Some(e) = self.entries.iter().find(|e| e.target == m.target)
        {
            m.session = e.session.clone();
        }
    }

    fn selected(&self) -> Option<&Entry> {
        self.entries.get(self.sel)
    }

    fn mini_entry(&self) -> Option<&Entry> {
        let m = self.mini.as_ref()?;
        self.entries.iter().find(|e| e.target == m.target)
    }

    fn running(e: &Entry) -> bool {
        matches!(
            e.row.state,
            AgentState::Running { .. } | AgentState::WaitingQuota { .. } | AgentState::Queued
        )
    }

    fn move_sel(&mut self, delta: i64) {
        if self.entries.is_empty() {
            return;
        }
        let n = self.entries.len() as i64;
        self.sel = ((self.sel as i64 + delta).rem_euclid(n)) as usize;
        self.confirming = None;
    }

    fn switch_mini(&mut self, delta: i64) {
        if self.entries.len() <= 1 {
            return;
        }
        self.move_sel(delta);
        self.open_mini();
    }

    fn do_stop(&mut self) {
        let e = if self.mini.is_some() {
            self.mini_entry()
        } else {
            self.selected()
        };
        let Some(e) = e else { return };
        if !Self::running(e) {
            self.status = Some("only running runs stop".into());
            return;
        }
        let (target, name) = (e.target.clone(), e.row.name.clone());
        if self.confirming.as_deref() != Some(target.as_str()) {
            self.confirming = Some(target);
            self.status = Some(format!("press again to stop {name}"));
            return;
        }
        self.confirming = None;
        let sid = owner_session(None);
        match backend(
            "stop",
            json!({"run_id": target, "session": {"id": sid.unwrap_or_default()}}),
            None,
            None,
        ) {
            Ok(v) => {
                self.status = v["content"]
                    .as_str()
                    .map(|t| t.lines().next().unwrap_or(t).to_string())
                    .or(Some("stopped".into()))
            }
            Err(e) => self.status = Some(format!("stop: {e:#}")),
        }
        self.reload();
    }

    fn open_mini(&mut self) {
        let Some(e) = self.selected() else { return };
        self.mini = Some(Mini {
            target: e.target.clone(),
            session: e.session.clone(),
            managed: e.managed,
            input: String::new(),
            scroll: 0,
            items: Vec::new(),
            fallback: Vec::new(),
            stamp: None,
            checked: Instant::now() - Duration::from_secs(10),
        });
        self.status = None;
        self.confirming = None;
        self.refresh_mini(true);
    }

    fn refresh_mini(&mut self, force: bool) {
        let Some(m) = &mut self.mini else { return };
        if !force && m.checked.elapsed() < Duration::from_millis(600) {
            return;
        }
        m.checked = Instant::now();
        if let Some(path) = session_path(&m.session)
            && let Ok(meta) = std::fs::metadata(&path)
        {
            let stamp = (meta.len(), meta.modified().unwrap_or(std::time::UNIX_EPOCH));
            if force || m.stamp != Some(stamp) {
                m.stamp = Some(stamp);
                m.items = parse_session(&path);
            }
            return;
        }
        if !force && !m.fallback.is_empty() && m.checked.elapsed() < Duration::from_secs(3) {
            return;
        }
        if let Ok(v) = backend(
            "view",
            json!({"run_id": menu_target(&m.target), "lines": 400}),
            None,
            None,
        ) {
            m.fallback = v["content"]
                .as_str()
                .unwrap_or("")
                .lines()
                .map(str::to_string)
                .collect();
        }
    }

    fn resume_in_gray(&mut self) -> bool {
        let Some(e) = self.mini_entry().or_else(|| self.selected()) else {
            return false;
        };
        if Self::running(e) {
            self.status = Some("still running — steer it here, or stop it first".into());
            return false;
        }
        if e.session.is_empty() {
            self.status = Some(if e.host.is_empty() {
                "no resumable session".into()
            } else {
                format!("its session is on {} — steer it here instead", e.host)
            });
            return false;
        }
        let session = e.session.clone();
        let file = paths::gray_home().join("pending-resume");
        if std::fs::write(&file, format!("{session}\n")).is_ok() {
            return true;
        }
        self.status = Some("could not write pending-resume".into());
        false
    }

    fn send(&mut self) {
        let Some(m) = &mut self.mini else { return };
        let msg = m.input.trim().to_string();
        if msg.is_empty() {
            return;
        }
        if !m.managed {
            self.status = Some("raw gray -p worker — view only".into());
            return;
        }
        m.input.clear();
        m.scroll = 0;
        m.items.push(Item::User(msg.clone()));
        let target = m.target.clone();
        match chat(&target, vec![msg], &[], None) {
            Ok(v) => {
                let t = v["content"].as_str().unwrap_or("sent");
                self.status = Some(t.lines().next().unwrap_or(t).to_string());
            }
            Err(e) => self.status = Some(format!("chat: {e:#}")),
        }
        self.reload();
        self.refresh_mini(true);
    }

    fn apply_settings(&mut self) {
        let Some(s) = self.settings.take() else {
            return;
        };
        let get = |k: &str| {
            s.fields
                .iter()
                .find(|(name, _)| name == k)
                .map(|(_, v)| v.clone())
        };
        let blank = |v: Option<String>| v.filter(|v| !v.trim().is_empty());
        let cap = get("max_running").and_then(|v| v.trim().parse::<u32>().ok());
        match settings(
            blank(get("model")),
            cap,
            blank(get("effort")),
            blank(get("context")),
        ) {
            Ok(_) => self.status = Some("settings saved".into()),
            Err(e) => self.status = Some(format!("settings: {e:#}")),
        }
    }
}

pub fn run() -> Result<()> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        println!("{}", menu()?["content"].as_str().unwrap_or("no runs"));
        return Ok(());
    }
    let mut panel = Panel::load();
    tui(&mut panel)
}

fn tui(panel: &mut Panel) -> Result<()> {
    use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, poll, read};
    use crossterm::{cursor, execute, terminal};
    use ratatui::Terminal;
    use ratatui::backend::CrosstermBackend;

    let th = theme();
    let hosted = std::env::var_os("GRAY_MODAL_THEME").is_some();
    terminal::enable_raw_mode()?;
    let mut out = std::io::stdout();
    if hosted {
        execute!(out, cursor::Hide)?;
    } else {
        execute!(out, terminal::EnterAlternateScreen, cursor::Hide)?;
    }
    let mut term = Terminal::new(CrosstermBackend::new(out))?;

    let mut refresh_at = Instant::now() + Duration::from_secs(3);
    let mut resume = false;
    loop {
        let live = panel.entries.iter().any(Panel::running);
        if Instant::now() >= refresh_at && (live || panel.mini.is_some()) {
            panel.reload();
            refresh_at = Instant::now() + Duration::from_secs(if live { 2 } else { 5 });
        }
        if panel.mini.is_some() {
            panel.refresh_mini(false);
        }
        term.draw(|f| draw(f, panel, &th))?;
        if !poll(Duration::from_millis(250))? {
            continue;
        }
        let ev = read()?;
        let Event::Key(key) = ev else { continue };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            break;
        }

        if let Some(m) = &mut panel.mini {
            let input_empty = m.input.is_empty();
            match key.code {
                KeyCode::Esc => {
                    if input_empty {
                        panel.mini = None;
                        panel.status = None;
                    } else {
                        m.input.clear();
                    }
                }
                KeyCode::Enter => panel.send(),
                KeyCode::Backspace => {
                    m.input.pop();
                }
                KeyCode::Up => m.scroll += 1,
                KeyCode::Down => m.scroll = m.scroll.saturating_sub(1),
                KeyCode::PageUp => m.scroll += 15,
                KeyCode::PageDown => m.scroll = m.scroll.saturating_sub(15),
                KeyCode::End => m.scroll = 0,
                KeyCode::Tab => panel.switch_mini(1),
                KeyCode::BackTab => panel.switch_mini(-1),
                KeyCode::Right if input_empty => panel.switch_mini(1),
                KeyCode::Left if input_empty => panel.switch_mini(-1),
                KeyCode::Char('r') if ctrl => {
                    panel.show_thinking = !panel.show_thinking;
                }
                KeyCode::Char('t') if ctrl => {
                    panel.hide_tools = !panel.hide_tools;
                }
                KeyCode::Char('d') if ctrl => panel.do_stop(),
                KeyCode::Char('o') if ctrl => {
                    if panel.resume_in_gray() {
                        resume = true;
                        break;
                    }
                }
                KeyCode::Char('u') if ctrl => m.input.clear(),
                KeyCode::Char(c) if !ctrl => {
                    m.input.push(c);
                    panel.confirming = None;
                }
                _ => {}
            }
            continue;
        }

        if let Some(s) = &mut panel.settings {
            if s.editing {
                match key.code {
                    KeyCode::Enter | KeyCode::Esc => s.editing = false,
                    KeyCode::Backspace => {
                        s.fields[s.sel].1.pop();
                    }
                    KeyCode::Char(c) => s.fields[s.sel].1.push(c),
                    _ => {}
                }
                continue;
            }
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => panel.apply_settings(),
                KeyCode::Left | KeyCode::Char('h') | KeyCode::Up | KeyCode::Char('k') => {
                    s.sel = (s.sel + s.fields.len() - 1) % s.fields.len()
                }
                KeyCode::Right
                | KeyCode::Char('l')
                | KeyCode::Down
                | KeyCode::Char('j')
                | KeyCode::Tab => s.sel = (s.sel + 1) % s.fields.len(),
                KeyCode::Enter => s.editing = true,
                _ => {}
            }
            continue;
        }

        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => break,
            KeyCode::Up | KeyCode::Char('k') => panel.move_sel(-1),
            KeyCode::Down | KeyCode::Char('j') => panel.move_sel(1),
            KeyCode::Enter | KeyCode::Char('v') | KeyCode::Right | KeyCode::Char('l') => {
                panel.open_mini()
            }
            KeyCode::Char('d') => panel.do_stop(),
            KeyCode::Char('o') => {
                if panel.resume_in_gray() {
                    resume = true;
                    break;
                }
            }
            KeyCode::Char('s') => panel.settings = Some(load_settings()),
            KeyCode::Char('a') => {
                panel.all = !panel.all;
                panel.sel = 0;
                panel.reload();
            }
            KeyCode::Char('r') => panel.reload(),
            _ => {}
        }
    }

    if hosted {
        let _ = execute!(term.backend_mut(), cursor::Show);
    } else {
        let _ = execute!(
            term.backend_mut(),
            terminal::LeaveAlternateScreen,
            cursor::Show
        );
    }
    let _ = terminal::disable_raw_mode();
    if resume {
        std::process::exit(0);
    }
    Ok(())
}
