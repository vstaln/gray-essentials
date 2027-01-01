use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use regex::Regex;
use serde_json::{Value, json};
use url::{Host, Url};

pub(crate) const JINA_READER_BASE: &str = "https://r.jina.ai";

static YTDLP_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) fn error_chain(e: &reqwest::Error) -> String {
    let mut out = e.to_string();
    let mut source = std::error::Error::source(e);
    while let Some(cause) = source {
        out.push_str(": ");
        out.push_str(&cause.to_string());
        source = cause.source();
    }
    out
}

pub(crate) async fn fetch_page(
    http: &reqwest::Client,
    url: &str,
) -> Result<(reqwest::StatusCode, String), reqwest::Error> {
    let resp = match http.get(url).send().await {
        Err(e) if e.is_timeout() || e.is_connect() => http.get(url).send().await?,
        other => other?,
    };
    let status = resp.status();
    Ok((status, resp.text().await?))
}

pub(crate) fn decode_html_entities(input: &str) -> String {
    let mut s = input
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">");
    static NUM_ENTITY: OnceLock<Regex> = OnceLock::new();
    let re = NUM_ENTITY.get_or_init(|| Regex::new(r"&#(?:x([0-9a-fA-F]+)|([0-9]+));").unwrap());
    s = re
        .replace_all(&s, |caps: &regex::Captures| {
            let code = caps
                .get(1)
                .and_then(|m| u32::from_str_radix(m.as_str(), 16).ok())
                .or_else(|| caps.get(2).and_then(|m| m.as_str().parse::<u32>().ok()));
            code.and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_else(|| caps[0].to_string())
        })
        .into_owned();
    s.replace("&amp;", "&")
}

pub(crate) fn strip_tags(html: &str) -> String {
    static SCRIPT_RE: OnceLock<Regex> = OnceLock::new();
    static STYLE_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    static WS_RE: OnceLock<Regex> = OnceLock::new();

    let script_re =
        SCRIPT_RE.get_or_init(|| Regex::new(r"(?is)<script[^>]*>.*?</script>").unwrap());
    let style_re = STYLE_RE.get_or_init(|| Regex::new(r"(?is)<style[^>]*>.*?</style>").unwrap());
    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap());
    let ws_re = WS_RE.get_or_init(|| Regex::new(r"\s+").unwrap());

    let no_script = script_re.replace_all(html, " ");
    let no_style = style_re.replace_all(&no_script, " ");
    let no_tags = tag_re.replace_all(&no_style, " ");
    let decoded = decode_html_entities(&no_tags);
    ws_re.replace_all(&decoded, " ").trim().to_string()
}

pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn is_non_public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || (o[0] == 100 && (o[1] & 0b1100_0000) == 64)
}

fn is_non_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_non_public_v4(v4);
    }
    let s = ip.segments();
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00
        || (s[0] & 0xffc0) == 0xfe80
}

pub(crate) fn is_public_http_url(raw: &str) -> bool {
    let Ok(parsed) = Url::parse(raw) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host() else {
        return false;
    };
    match host {
        Host::Ipv4(ip) => !is_non_public_v4(ip),
        Host::Ipv6(ip) => !is_non_public_v6(ip),
        Host::Domain(dom) => {
            let d = dom.trim_end_matches('.').to_ascii_lowercase();
            if d.is_empty()
                || d == "localhost"
                || d.ends_with(".localhost")
                || d.ends_with(".local")
                || d.ends_with(".internal")
                || d == "r.jina.ai"
                || d.ends_with(".jina.ai")
            {
                return false;
            }
            if let Ok(ip) = d.parse::<IpAddr>() {
                return match ip {
                    IpAddr::V4(v4) => !is_non_public_v4(v4),
                    IpAddr::V6(v6) => !is_non_public_v6(v6),
                };
            }
            true
        }
    }
}

pub(crate) fn needs_reader_fallback(
    status: reqwest::StatusCode,
    raw_html: &str,
    stripped: &str,
) -> bool {
    if matches!(status.as_u16(), 401 | 403 | 429 | 451 | 503) {
        return true;
    }
    if !status.is_success() {
        return false;
    }
    if stripped.len() >= 200 {
        return false;
    }
    let looks_html = raw_html.contains('<') && raw_html.contains('>');
    if !looks_html {
        return false;
    }
    if stripped.is_empty() && raw_html.len() > 256 {
        return true;
    }
    let low_text = stripped.to_ascii_lowercase();
    let low_raw = raw_html.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "enable javascript",
        "javascript is required",
        "javascript is not available",
        "please turn javascript on",
        "just a moment",
        "checking your browser",
        "cf-browser-verification",
        "attention required",
        "access denied",
        "you need to enable javascript",
    ];
    if MARKERS
        .iter()
        .any(|m| low_text.contains(m) || low_raw.contains(m))
    {
        return true;
    }
    raw_html.len() > 1500
        && (low_raw.contains("id=\"root\"")
            || low_raw.contains("id=\"app\"")
            || low_raw.contains("id=\"__next\"")
            || low_raw.contains("<noscript"))
}

fn jina_disabled() -> bool {
    std::env::var("GRAY_SEARCH_NO_JINA")
        .ok()
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

async fn fetch_jina_reader(http: &reqwest::Client, jina_base: &str, url: &str) -> Option<String> {
    if jina_disabled() {
        return None;
    }
    let target = format!("{}/{}", jina_base.trim_end_matches('/'), url);
    let resp = http
        .get(&target)
        .header("Accept", "text/plain")
        .header("X-Return-Format", "markdown")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().await.ok()?;
    let trimmed = body.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn valid_yt_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) fn youtube_video_id(raw: &str) -> Option<String> {
    let parsed = Url::parse(raw).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    let host = host.trim_start_matches("www.");
    if host == "youtu.be" {
        let seg = parsed.path_segments()?.next()?;
        return valid_yt_id(seg).then(|| seg.to_string());
    }
    if matches!(
        host,
        "youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtube-nocookie.com"
    ) {
        let segs: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        if segs.first().copied() == Some("watch") {
            for (k, v) in parsed.query_pairs() {
                if k == "v" && valid_yt_id(&v) {
                    return Some(v.into_owned());
                }
            }
        }
        if matches!(
            segs.first().copied(),
            Some("shorts" | "embed" | "live" | "v")
        ) && let Some(id) = segs.get(1).copied()
            && valid_yt_id(id)
        {
            return Some(id.to_string());
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CaptionTrack {
    pub lang: String,
    pub is_auto: bool,
    pub base_url: String,
}

pub(crate) fn pick_caption_track(tracks: &[CaptionTrack]) -> Option<&CaptionTrack> {
    let is_en = |lang: &str| {
        let l = lang.to_ascii_lowercase();
        l == "en" || l.starts_with("en-") || l.starts_with("en_")
    };
    tracks
        .iter()
        .find(|t| !t.is_auto && is_en(&t.lang))
        .or_else(|| tracks.iter().find(|t| t.is_auto && is_en(&t.lang)))
        .or_else(|| tracks.iter().find(|t| !t.is_auto))
        .or_else(|| tracks.first())
}

pub(crate) fn parse_timedtext_xml(xml: &str) -> String {
    static BLOCK_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    static WS_RE: OnceLock<Regex> = OnceLock::new();

    let block_re =
        BLOCK_RE.get_or_init(|| Regex::new(r"(?is)<(?:p|text)\b[^>]*>(.*?)</(?:p|text)>").unwrap());
    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap());
    let ws_re = WS_RE.get_or_init(|| Regex::new(r"\s+").unwrap());

    let mut lines: Vec<String> = Vec::new();
    for caps in block_re.captures_iter(xml) {
        let inner = tag_re.replace_all(&caps[1], "");
        // YouTube timedtext sometimes double-encodes entities (e.g. &amp;#39;).
        let decoded = decode_html_entities(&decode_html_entities(&inner));
        let clean = ws_re.replace_all(&decoded, " ").trim().to_string();
        if clean.is_empty() {
            continue;
        }
        if lines.last().map(String::as_str) != Some(clean.as_str()) {
            lines.push(clean);
        }
    }
    lines.join("\n")
}

pub(crate) fn parse_vtt(vtt: &str) -> String {
    static INLINE_TAG_RE: OnceLock<Regex> = OnceLock::new();
    static WS_RE: OnceLock<Regex> = OnceLock::new();

    let tag_re = INLINE_TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    let ws_re = WS_RE.get_or_init(|| Regex::new(r"\s+").unwrap());

    let mut out: Vec<String> = Vec::new();
    let mut skip_block = false;
    for raw_line in vtt.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            skip_block = false;
            continue;
        }
        if skip_block {
            continue;
        }
        if line.starts_with("WEBVTT")
            || line.starts_with("Kind:")
            || line.starts_with("Language:")
            || line.contains("-->")
            || line.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        if line.starts_with("NOTE") || line.starts_with("STYLE") || line.starts_with("REGION") {
            skip_block = true;
            continue;
        }
        let stripped = tag_re.replace_all(line, "");
        let decoded = decode_html_entities(&stripped);
        let clean = ws_re.replace_all(&decoded, " ").trim().to_string();
        if clean.is_empty() {
            continue;
        }
        if let Some(prev) = out.last_mut() {
            if *prev == clean || prev.ends_with(&clean) {
                continue;
            }
            if clean.starts_with(prev.as_str()) {
                *prev = clean;
                continue;
            }
        }
        out.push(clean);
    }
    out.join("\n")
}

async fn fetch_youtube_innertube(http: &reqwest::Client, video_id: &str) -> Option<String> {
    let resp = http
        .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header(
            "User-Agent",
            "com.google.android.youtube/20.10.38 (Linux; U; Android 14)",
        )
        .json(&json!({
            "context": {
                "client": {
                    "clientName": "ANDROID",
                    "clientVersion": "20.10.38",
                    "hl": "en"
                }
            },
            "videoId": video_id
        }))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let data: Value = resp.json().await.ok()?;
    let title = data
        .pointer("/videoDetails/title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let raw_tracks = data
        .pointer("/captions/playerCaptionsTracklistRenderer/captionTracks")
        .and_then(Value::as_array)?;
    let tracks: Vec<CaptionTrack> = raw_tracks
        .iter()
        .filter_map(|t| {
            Some(CaptionTrack {
                lang: t.get("languageCode")?.as_str()?.to_string(),
                is_auto: t.get("kind").and_then(Value::as_str) == Some("asr"),
                base_url: t.get("baseUrl")?.as_str()?.to_string(),
            })
        })
        .collect();
    let chosen = pick_caption_track(&tracks)?;
    let cap_resp = http.get(&chosen.base_url).send().await.ok()?;
    if !cap_resp.status().is_success() {
        return None;
    }
    let xml = cap_resp.text().await.ok()?;
    let transcript = parse_timedtext_xml(&xml);
    if transcript.trim().is_empty() {
        return None;
    }
    let kind = if chosen.is_auto { "auto" } else { "manual" };
    let mut header = String::new();
    if !title.is_empty() {
        header.push_str(&format!("Title: {title}\n"));
    }
    header.push_str(&format!(
        "URL: https://www.youtube.com/watch?v={video_id}\nCaptions: {} ({kind})\n\n",
        chosen.lang
    ));
    Some(format!("{header}{transcript}"))
}

fn on_path(bin: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&paths).any(|dir| {
        let p = dir.join(bin);
        p.is_file()
    })
}

async fn fetch_youtube_ytdlp(video_id: &str) -> Option<String> {
    if !on_path("yt-dlp") {
        return None;
    }
    let seq = YTDLP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_dir = std::env::temp_dir().join(format!("gray-search-yt-{}-{seq}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).ok()?;

    let out_tmpl = tmp_dir.join("v").display().to_string();
    let url = format!("https://www.youtube.com/watch?v={video_id}");
    let mut cmd = tokio::process::Command::new("yt-dlp");
    if on_path("node") {
        cmd.args(["--js-runtimes", "node"]);
    }
    cmd.args([
        "--skip-download",
        "--write-subs",
        "--write-auto-subs",
        "--sub-langs",
        "en.*,en",
        "--sub-format",
        "vtt",
        "--no-playlist",
        "--quiet",
        "-o",
        &out_tmpl,
        &url,
    ]);
    cmd.stdout(std::process::Stdio::null());
    cmd.stderr(std::process::Stdio::null());

    let run = tokio::time::timeout(std::time::Duration::from_secs(25), cmd.status()).await;
    let mut result = None;
    if let Ok(Ok(status)) = run
        && status.success()
        && let Ok(entries) = std::fs::read_dir(&tmp_dir)
    {
        let mut vtts: Vec<std::path::PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("vtt"))
            .collect();
        vtts.sort();
        if let Some(first) = vtts.first()
            && let Ok(raw) = std::fs::read_to_string(first)
        {
            let text = parse_vtt(&raw);
            if !text.trim().is_empty() {
                result = Some(format!("URL: {url}\nCaptions: yt-dlp\n\n{text}"));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
    result
}

pub(crate) async fn web_fetch(
    http: &reqwest::Client,
    url: &str,
    max_chars: usize,
) -> Result<String, String> {
    web_fetch_with(http, url, max_chars, JINA_READER_BASE, false).await
}

pub(crate) async fn web_fetch_with(
    http: &reqwest::Client,
    url: &str,
    max_chars: usize,
    jina_base: &str,
    allow_private_jina: bool,
) -> Result<String, String> {
    if let Some(video_id) = youtube_video_id(url) {
        if let Some(transcript) = fetch_youtube_innertube(http, &video_id).await {
            return Ok(truncate_chars(&transcript, max_chars));
        }
        if let Some(transcript) = fetch_youtube_ytdlp(&video_id).await {
            return Ok(truncate_chars(&transcript, max_chars));
        }
    }

    let jina_ok = allow_private_jina || is_public_http_url(url);
    match fetch_page(http, url).await {
        Ok((status, html)) if status.is_success() => {
            let text = strip_tags(&html);
            if needs_reader_fallback(status, &html, &text)
                && jina_ok
                && let Some(md) = fetch_jina_reader(http, jina_base, url).await
            {
                return Ok(truncate_chars(&md, max_chars));
            }
            Ok(truncate_chars(&text, max_chars))
        }
        Ok((status, html)) => {
            if needs_reader_fallback(status, &html, "")
                && jina_ok
                && let Some(md) = fetch_jina_reader(http, jina_base, url).await
            {
                return Ok(truncate_chars(&md, max_chars));
            }
            Err(format!("HTTP {status} fetching {url}"))
        }
        Err(e) => Err(error_chain(&e)),
    }
}
