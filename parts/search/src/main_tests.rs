use super::*;

#[test]
fn strip_tags_removes_scripts_and_collapses_whitespace() {
    let html = "<p>Hello <b>world</b><script>var x=1;</script></p>  <p>again</p>";
    assert_eq!(strip_tags(html), "Hello world again");
}

#[test]
fn strip_tags_handles_style_block() {
    assert_eq!(strip_tags("<style>.a{color:red}</style><p>x</p>"), "x");
}

#[test]
fn bing_link_passes_through_direct_urls() {
    assert_eq!(bing_link("https://example.com/"), "https://example.com/");
}

#[test]
fn bing_link_decodes_ck_redirect_base64() {
    // u=a1a<base64url(url)>
    let raw = "https://www.bing.com/ck/a?!&p=1&u=a1aHR0cHM6Ly93d3cuc3BlZWR0ZXN0Lm5ldC8&v=2";
    assert_eq!(bing_link(raw), "https://www.speedtest.net/");
}

#[test]
fn bing_link_decodes_with_amp_escapes() {
    let raw = "https://www.bing.com/ck/a?!&amp;&amp;p=1&amp;u=a1aHR0cHM6Ly93d3cuc3BlZWR0ZXN0Lm5ldC8&amp;v=2";
    assert_eq!(bing_link(raw), "https://www.speedtest.net/");
}

#[tokio::test]
async fn search_unknown_pinned_provider_errors_without_network() {
    let http = ua_client().unwrap();
    let err = search(&http, "q", 1, Some("nope")).await.unwrap_err();
    assert_eq!(err, "unknown provider 'nope'");
}

#[tokio::test]
async fn search_with_no_keys_and_invalid_pinned_falls_through_all() {
    // pinned searxng but no SEARXNG_BASE_URL -> None for all, no network touched
    let http = ua_client().unwrap();
    // SAFETY: single-threaded test process; env not shared with other threads
    // beyond this point. Edition 2024 marks set_var unsafe.
    unsafe { std::env::set_var("SEARXNG_BASE_URL", "") };
    let err = search(&http, "q", 1, Some("searxng")).await.unwrap_err();
    assert_eq!(err, "searxng: no results (or its key is not set)");
}

#[test]
fn relevance_gate_keeps_real_results_and_drops_spam() {
    let q = "droidrun github";
    let real = Result_ {
        title: "droidrun/droidrun: control Android via LLM agents".into(),
        url: "https://github.com/droidrun/droidrun".into(),
        snippet: String::new(),
    };
    let spam = Result_ {
        title: "hot singles in your area".into(),
        url: "https://spam.example/x".into(),
        snippet: String::new(),
    };
    assert!(result_relevant(q, &real));
    assert!(!result_relevant(q, &spam));
}

#[test]
fn relevance_gate_handles_stopword_only_queries() {
    // A query whose tokens are all stopwords falls back to len>=3 tokens —
    // it must not vacuously reject everything.
    let r = Result_ {
        title: "How to use GitHub".into(),
        url: "https://docs.github.com/".into(),
        snippet: String::new(),
    };
    assert!(result_relevant("how to", &r));
}

fn names(m: &Value, key: &str) -> Vec<String> {
    m[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().or(t.as_str()).unwrap().to_string())
        .collect()
}

#[test]
fn without_parts_the_plugin_offers_what_it_always_did() {
    let m = manifest_json(&parts::Parts::with(&[]));
    assert_eq!(names(&m, "tools"), ["web_search", "web_fetch"]);
    assert_eq!(names(&m, "commands"), ["/search"]);
    assert_eq!(names(&m, "parts"), ["browse", "searchapi", "web"]);
    assert!(
        PARTS.iter().all(|p| !p.default),
        "people who only searched before must see no new tools"
    );
}

#[test]
fn each_part_brings_back_its_plugins_tools_and_commands() {
    let m = manifest_json(&parts::Parts::with(&["browse", "searchapi", "web"]));
    assert_eq!(
        names(&m, "tools"),
        [
            "web_search",
            "web_fetch",
            "browse",
            "browse_pdf",
            "browse_youtube",
            "gh_clone",
            "brave_web_search",
            "serpapi_search",
            "linkup_search",
            "web_query",
        ]
    );
    assert_eq!(names(&m, "commands"), ["/search", "/searchapi"]);
    assert!(m["command_descriptions"]["/searchapi"].is_string());
}

#[test]
fn every_part_tool_reaches_its_plugin_and_only_while_the_part_is_on() {
    let on = parts::Parts::with(&["browse", "searchapi", "web"]);
    let off = parts::Parts::with(&[]);
    // Empty arguments are refused before anything touches the network.
    for tool in [
        "browse",
        "browse_pdf",
        "pdf_extract",
        "browse_youtube",
        "youtube_transcript",
        "gh_clone",
        "brave_web_search",
        "serpapi_search",
        "linkup_search",
        "web_query",
    ] {
        let r = part_tool(&on, tool, &json!({})).unwrap_or_else(|| panic!("{tool} has no owner"));
        assert_eq!(r["is_error"], true, "{tool}");
        assert!(
            !r["content"].as_str().unwrap().contains("unknown tool"),
            "{tool}"
        );
        assert!(part_tool(&off, tool, &json!({})).is_none(), "{tool}");
    }
    assert!(part_tool(&on, "nope", &json!({})).is_none());
}

#[test]
fn decode_html_entities_handles_named_and_numeric() {
    assert_eq!(
        decode_html_entities("Tom &amp; Jerry&#39;s &quot;A&quot; &lt;b&gt; &#x21; &#65;&nbsp;Z"),
        "Tom & Jerry's \"A\" <b> ! A Z"
    );
}

#[test]
fn youtube_video_id_parses_all_common_formats() {
    assert_eq!(
        youtube_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s").as_deref(),
        Some("dQw4w9WgXcQ")
    );
    assert_eq!(
        youtube_video_id("https://youtu.be/dQw4w9WgXcQ?si=abc").as_deref(),
        Some("dQw4w9WgXcQ")
    );
    assert_eq!(
        youtube_video_id("https://m.youtube.com/shorts/dQw4w9WgXcQ").as_deref(),
        Some("dQw4w9WgXcQ")
    );
    assert_eq!(
        youtube_video_id("https://www.youtube.com/live/dQw4w9WgXcQ").as_deref(),
        Some("dQw4w9WgXcQ")
    );
    assert_eq!(
        youtube_video_id("https://www.youtube.com/embed/dQw4w9WgXcQ").as_deref(),
        Some("dQw4w9WgXcQ")
    );
    assert_eq!(youtube_video_id("https://www.youtube.com/@channel"), None);
    assert_eq!(
        youtube_video_id("https://example.com/watch?v=dQw4w9WgXcQ"),
        None
    );
    assert_eq!(youtube_video_id("https://youtu.be/short"), None);
}

#[test]
fn pick_caption_track_prefers_manual_english_over_auto_over_other() {
    let tracks = vec![
        CaptionTrack {
            lang: "es".into(),
            is_auto: false,
            base_url: "es".into(),
        },
        CaptionTrack {
            lang: "en".into(),
            is_auto: true,
            base_url: "en-asr".into(),
        },
        CaptionTrack {
            lang: "en-US".into(),
            is_auto: false,
            base_url: "en-man".into(),
        },
    ];
    assert_eq!(pick_caption_track(&tracks).unwrap().base_url, "en-man");

    let no_manual_en = vec![
        CaptionTrack {
            lang: "es".into(),
            is_auto: false,
            base_url: "es".into(),
        },
        CaptionTrack {
            lang: "en".into(),
            is_auto: true,
            base_url: "en-asr".into(),
        },
    ];
    assert_eq!(
        pick_caption_track(&no_manual_en).unwrap().base_url,
        "en-asr"
    );

    let only_other = vec![
        CaptionTrack {
            lang: "fr".into(),
            is_auto: true,
            base_url: "fr-asr".into(),
        },
        CaptionTrack {
            lang: "de".into(),
            is_auto: false,
            base_url: "de-man".into(),
        },
    ];
    assert_eq!(pick_caption_track(&only_other).unwrap().base_url, "de-man");
}

#[test]
fn parse_timedtext_xml_handles_format3_and_classic_entities() {
    let xml = r#"<?xml version="1.0" encoding="utf-8" ?><timedtext format="3"><body>
        <p t="0" d="1000"><s>We&amp;#39;re</s> <s>no strangers</s></p>
        <p t="1000" d="1000">We&#39;re no strangers</p>
        <p t="2000" d="1000">to love &amp; joy</p>
    </body></timedtext>"#;
    assert_eq!(
        parse_timedtext_xml(xml),
        "We're no strangers\nto love & joy"
    );

    let classic = r#"<transcript><text start="0">Hello &amp;amp; hi</text><text start="1">World</text></transcript>"#;
    assert_eq!(parse_timedtext_xml(classic), "Hello & hi\nWorld");
}

#[test]
fn parse_vtt_strips_headers_timings_tags_and_rolling_duplicates() {
    let vtt = "WEBVTT\nKind: captions\nLanguage: en\n\n00:00:01.000 --> 00:00:03.000\n<c>Hello</c> world\n\n00:00:03.000 --> 00:00:05.000\nHello world\nHello world again\n\nNOTE ignore this\nstill note\n\n00:00:05.000 --> 00:00:06.000\nDone &amp; dusted\n";
    assert_eq!(parse_vtt(vtt), "Hello world again\nDone & dusted");
}

#[test]
fn is_public_http_url_blocks_private_loopback_and_jina() {
    assert!(is_public_http_url("https://example.com/page"));
    assert!(is_public_http_url("http://1.1.1.1/"));
    assert!(!is_public_http_url("http://localhost:8080/secret"));
    assert!(!is_public_http_url("http://127.0.0.1:3000/"));
    assert!(!is_public_http_url("http://10.0.0.1/admin"));
    assert!(!is_public_http_url("http://192.168.1.1/"));
    assert!(!is_public_http_url("http://172.16.0.5/"));
    assert!(!is_public_http_url("http://100.64.0.1/"));
    assert!(!is_public_http_url("http://[::1]:8000/"));
    assert!(!is_public_http_url("http://printer.local/"));
    assert!(!is_public_http_url("https://r.jina.ai/https://example.com"));
    assert!(!is_public_http_url("file:///etc/passwd"));
}

#[test]
fn needs_reader_fallback_triggers_on_blocks_and_js_shells() {
    use reqwest::StatusCode;
    assert!(needs_reader_fallback(StatusCode::FORBIDDEN, "blocked", ""));
    assert!(needs_reader_fallback(StatusCode::TOO_MANY_REQUESTS, "", ""));
    assert!(!needs_reader_fallback(
        StatusCode::NOT_FOUND,
        "not found",
        ""
    ));
    assert!(needs_reader_fallback(
        StatusCode::OK,
        "<html><body>Please enable JavaScript to view this page.</body></html>",
        "Please enable JavaScript to view this page."
    ));
    let spa = format!(
        "<html><body><div id=\"root\"></div><!-- {} --></body></html>",
        "x".repeat(1600)
    );
    assert!(needs_reader_fallback(StatusCode::OK, &spa, ""));
    let normal = "a".repeat(250);
    assert!(!needs_reader_fallback(
        StatusCode::OK,
        &format!("<p>{normal}</p>"),
        &normal
    ));
}

async fn spawn_mock_http(status: &'static str, body: &'static str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for _ in 0..4 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn web_fetch_falls_back_to_reader_on_403_and_js_shell() {
    let http = ua_client().unwrap();
    let blocked = spawn_mock_http("403 Forbidden", "<html>Cloudflare</html>").await;
    let reader = spawn_mock_http("200 OK", "# Rendered Markdown Article").await;

    let got = web_fetch_with(&http, &format!("{blocked}/article"), 4000, &reader, true)
        .await
        .unwrap();
    assert_eq!(got, "# Rendered Markdown Article");

    // Private loopback URL must NOT fall back to reader when allow_private_jina is false.
    let err = web_fetch_with(&http, &format!("{blocked}/article"), 4000, &reader, false)
        .await
        .unwrap_err();
    assert!(err.contains("403"), "got {err}");

    let js_shell = spawn_mock_http(
        "200 OK",
        "<html><body><noscript>You need to enable JavaScript to run this app.</noscript></body></html>",
    )
    .await;
    let got2 = web_fetch_with(&http, &format!("{js_shell}/app"), 4000, &reader, true)
        .await
        .unwrap();
    assert_eq!(got2, "# Rendered Markdown Article");
}
