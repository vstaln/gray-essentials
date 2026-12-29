use ratatui::style::Color;

#[derive(Clone, Copy)]
pub struct Theme {
    pub surface: Color,
    pub raised: Color,
    pub input: Color,
    pub faint: Color,
    pub dim: Color,
    pub muted: Color,
    pub body: Color,
    pub bright: Color,
    pub accent: Color,
    pub accent_soft: Color,
    pub success: Color,
    pub error: Color,
    pub rose: Color,
    pub tool_accent: Color,
    pub tool_command: Color,
    pub tool_dim: Color,
}

pub fn theme() -> Theme {
    let rgb = |r, g, b| Color::Rgb(r, g, b);
    let mut t = Theme {
        surface: rgb(22, 22, 22),
        raised: rgb(28, 28, 28),
        input: rgb(32, 32, 32),
        faint: rgb(70, 70, 70),
        dim: rgb(110, 110, 110),
        muted: rgb(140, 140, 140),
        body: rgb(225, 225, 225),
        bright: rgb(240, 240, 240),
        accent: rgb(246, 173, 126),
        accent_soft: rgb(254, 215, 170),
        success: rgb(74, 222, 128),
        error: rgb(239, 68, 68),
        rose: rgb(254, 205, 211),
        tool_accent: rgb(158, 206, 106),
        tool_command: rgb(224, 175, 104),
        tool_dim: rgb(108, 108, 108),
    };
    let env = std::env::var("GRAY_MODAL_THEME").unwrap_or_default();
    for pair in env.split(',') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        let v = v.trim_start_matches('#');
        if v.len() != 6 {
            continue;
        }
        let p = |i: usize| u8::from_str_radix(&v[i..i + 2], 16).ok();
        let (Some(r), Some(g), Some(b)) = (p(0), p(2), p(4)) else {
            continue;
        };
        let c = rgb(r, g, b);
        match k {
            "surface_bg" => t.surface = c,
            "raised_bg" => t.raised = c,
            "input_bg" => t.input = c,
            "text_faint" => t.faint = c,
            "text_dim" => t.dim = c,
            "text_muted" => t.muted = c,
            "text_body" => t.body = c,
            "text_bright" => t.bright = c,
            "accent" => t.accent = c,
            "accent_soft" => t.accent_soft = c,
            "success" => t.success = c,
            "error" => t.error = c,
            "rose" => t.rose = c,
            "tool_accent" => t.tool_accent = c,
            "tool_command" => t.tool_command = c,
            "tool_dim" => t.tool_dim = c,
            _ => {}
        }
    }
    t
}
