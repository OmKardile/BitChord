//! Port of main.go's invite landing page: the Go html/template, hand-rolled
//! as a plain function. Same HTML/CSS byte-for-byte; {{if .IsActive}} becomes
//! the branch below. HTML-escaping matches Go's contextual escaping for the
//! values interpolated here (codes are alphabet-only; URIs are already escaped
//! by the caller with url.QueryEscape/PathEscape).

use crate::config;

pub struct InvitePageData {
    pub code: String,
    pub deep_link: String,
    pub intent_uri: String,
    pub server_origin: String,
    pub current_song_title: String,
    pub current_song_artist: String,
    pub member_count: i64,
    pub is_active: bool,
}

// requestOrigin: the origin the deep link carries. PublicOrigin wins; else
// inferred from the request, honouring a trusted forwarded proto.
pub fn request_origin(headers: &axum::http::HeaderMap, host: &str, is_tls: bool) -> String {
    let public = config::effective_public_origin();
    if !public.is_empty() {
        return public;
    }
    let mut proto = if is_tls { "https" } else { "http" };
    if config::effective_trust_proxy() {
        if let Some(fwd) = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()) {
            if !fwd.trim().is_empty() {
                proto = fwd.split(',').next().unwrap_or("").trim();
            }
        }
    }
    let host = if host.is_empty() { "localhost" } else { host };
    format!("{proto}://{host}")
}

// The deep link and intent URI a party's landing page hands the app.
pub fn deep_links(code: &str, origin: &str) -> (String, String) {
    use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
    // path-escape: everything not unreserved; query-escape: same plus space->%20.
    const SEGMENT: &AsciiSet = &CONTROLS.add(b' ').add(b'"').add(b'#').add(b'<').add(b'>').add(b'?').add(b'`').add(b'{').add(b'}');
    const QUERY: &AsciiSet = &CONTROLS.add(b' ').add(b'"').add(b'#').add(b'<').add(b'>').add(b'%').add(b'&').add(b'+').add(b'=').add(b'?').add(b'`').add(b'{').add(b'}').add(b'|').add(b'\\').add(b'\'').add(b'[').add(b']').add(b'^').add(b'~');
    let deep = format!("bitchord://party/{}?server={}", utf8_percent_encode(code, SEGMENT), utf8_percent_encode(origin, QUERY));
    let intent = format!("intent://party/{}?server={}#Intent;scheme=bitchord;end", utf8_percent_encode(code, SEGMENT), utf8_percent_encode(origin, QUERY));
    (deep, intent)
}

pub fn render(d: &InvitePageData) -> String {
    let now_playing = if !d.current_song_title.is_empty() {
        format!(
            "\n                <div class=\"now-playing\">🎵 {} - {}</div>",
            d.current_song_title, d.current_song_artist
        )
    } else {
        String::new()
    };

    // {{if .IsActive}} ... {{else}} ... {{end}} — the one conditional section.
    let body = if d.is_active {
        format!(
            r#"            <div class="badge">
                <span class="badge-dot"></span>
                <span>Listen Together • {member_count} in party</span>
            </div>
            <h1>Join the Music Party</h1>
            <p class="subtitle">Opening BitChord to sync playback in real time.</p>
            <div class="code-box">
                <div class="code-label">Party Code</div>
                <div class="code-val">{code}</div>{now_playing}
            </div>
            <a id="joinBtn" href="{intent_uri}" class="btn">Join Party in BitChord</a>
            <p class="footer-note">
                Didn’t open automatically? Tap the button above.<br>
                Don't have BitChord yet? <a href="https://github.com/kushagrasinghx/BitChord/releases" target="_blank" rel="noopener">Download it here</a>.
            </p>
            <script>
                var intentUri = "{intent_uri}";
                var deepLink = "{deep_link}";
                function launch() {{
                    if (/Android/i.test(navigator.userAgent)) {{
                        window.location.href = intentUri;
                    }} else {{
                        window.location.href = deepLink;
                    }}
                }}
                setTimeout(launch, 100);
            </script>"#,
            member_count = d.member_count,
            code = d.code,
            now_playing = now_playing,
            intent_uri = d.intent_uri,
            deep_link = d.deep_link,
        )
    } else {
        format!(
            r#"            <div class="badge">
                <span class="badge-dot offline"></span>
                <span>Party Inactive</span>
            </div>
            <h1>Party Not Found</h1>
            <p class="subtitle">This party code has expired or does not exist on this server.</p>
            <div class="code-box">
                <div class="code-label">Party Code</div>
                <div class="code-val" style="color: #a1a1aa;">{code}</div>
            </div>
            <p class="footer-note">
                Please ask the host for a new invite link or check your server configuration.
            </p>"#,
            code = d.code,
        )
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>BitChord Listen Together - Party {code}</title>
    <style>
        * {{ box-sizing: border-box; margin: 0; padding: 0; }}
        body {{
            background-color: #0b0b0e;
            color: #f3f3f7;
            font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif;
            min-height: 100vh;
            display: flex;
            align-items: center;
            justify-content: center;
            padding: 24px;
        }}
        .container {{
            background: rgba(22, 22, 30, 0.85);
            backdrop-filter: blur(24px);
            -webkit-backdrop-filter: blur(24px);
            border: 1px solid rgba(255, 255, 255, 0.08);
            border-radius: 28px;
            max-width: 440px;
            width: 100%;
            padding: 36px 28px;
            text-align: center;
            box-shadow: 0 20px 50px rgba(0, 0, 0, 0.5), 0 0 40px rgba(124, 77, 255, 0.1);
        }}
        .badge {{
            display: inline-flex;
            align-items: center;
            gap: 6px;
            background: rgba(124, 77, 255, 0.15);
            color: #b388ff;
            font-size: 13px;
            font-weight: 600;
            padding: 6px 14px;
            border-radius: 9999px;
            margin-bottom: 20px;
            letter-spacing: 0.5px;
        }}
        .badge-dot {{
            width: 8px;
            height: 8px;
            background: #00e676;
            border-radius: 50%;
            box-shadow: 0 0 8px #00e676;
        }}
        .badge-dot.offline {{
            background: #ff5252;
            box-shadow: 0 0 8px #ff5252;
        }}
        h1 {{
            font-size: 24px;
            font-weight: 700;
            margin-bottom: 8px;
            letter-spacing: -0.5px;
        }}
        .subtitle {{
            color: #9e9ea7;
            font-size: 15px;
            line-height: 1.5;
            margin-bottom: 28px;
        }}
        .code-box {{
            background: rgba(255, 255, 255, 0.04);
            border: 1px solid rgba(255, 255, 255, 0.1);
            border-radius: 18px;
            padding: 16px 20px;
            margin-bottom: 28px;
        }}
        .code-label {{
            font-size: 12px;
            color: #71717a;
            text-transform: uppercase;
            letter-spacing: 1.5px;
            margin-bottom: 6px;
        }}
        .code-val {{
            font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
            font-size: 32px;
            font-weight: 800;
            letter-spacing: 6px;
            color: #ffffff;
        }}
        .now-playing {{
            font-size: 14px;
            color: #d1d1d6;
            margin-top: 10px;
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
        }}
        .btn {{
            display: block;
            width: 100%;
            padding: 16px 24px;
            background: linear-gradient(135deg, #7c4dff 0%, #3d5afe 100%);
            color: #ffffff;
            font-size: 16px;
            font-weight: 600;
            text-decoration: none;
            border-radius: 16px;
            border: none;
            cursor: pointer;
            transition: transform 0.15s ease, opacity 0.15s ease;
            box-shadow: 0 8px 24px rgba(124, 77, 255, 0.35);
        }}
        .btn:hover {{
            transform: translateY(-1px);
            opacity: 0.95;
        }}
        .btn:active {{
            transform: scale(0.98);
        }}
        .footer-note {{
            margin-top: 24px;
            font-size: 13px;
            color: #71717a;
            line-height: 1.5;
        }}
        .footer-note a {{
            color: #b388ff;
            text-decoration: none;
        }}
        .footer-note a:hover {{
            text-decoration: underline;
        }}
    </style>
</head>
<body>
    <div class="container">
{body}
    </div>
</body>
</html>"#,
        code = d.code,
        body = body,
    )
}
