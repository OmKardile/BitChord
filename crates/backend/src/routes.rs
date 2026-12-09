//! Every HTTP and WebSocket route, ported from `main.go`: the REST party
//! endpoints, the presence heartbeat, the live badge SVG, the invite landing
//! page, and the WebSocket control protocol.

use crate::clock;
use crate::codes;
use crate::config::config;
use crate::party::track_from_wire;
use crate::presence::Platform;
use crate::state::{client_ip, AppState};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Json, Response};
use axum::routing::{get, post};
use axum::Router;
use bitchord_shared::party::{
    actions, control_action, frames, ApiError, JoinRequest, PartyPreview, PartyPreviewMember,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(handle_root))
        .route("/healthz", get(handle_healthz))
        .route("/api/time", get(handle_time))
        .route("/api/parties", post(handle_create_party))
        .route("/api/parties/:code/join", post(handle_join_party))
        .route("/api/parties/:code", get(handle_get_party))
        .route("/api/parties/:code/preview", get(handle_preview_party))
        .route("/api/parties/:code/leave", post(handle_leave_party))
        .route("/api/presence", post(handle_presence))
        .route("/api/stats/live", get(handle_live_stats))
        .route("/api/stats/live/badge.svg", get(handle_live_badge))
        .route("/invite/:code", get(handle_invite_landing))
        .route("/ws/parties/:code", get(handle_websocket))
        .with_state(state)
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn parse_bearer_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get(http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

fn parse_socket_token(headers: &HeaderMap) -> Option<String> {
    if let Some(token) = parse_bearer_token(headers) {
        return Some(token);
    }
    // A browser cannot set headers on a WebSocket, so the web player offers
    // the token as a subprotocol instead. The server answers `bitchord.v1`
    // and never echoes the token.
    headers
        .get(http::header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|v| v.to_str().ok())
        .and_then(|protocols| {
            protocols
                .split(',')
                .map(str::trim)
                .find_map(|p| p.strip_prefix("bitchord.token."))
        })
        .map(str::to_string)
}

fn json_response(status: StatusCode, value: Value) -> Response {
    (status, Json(value)).into_response()
}

fn json_error(status: StatusCode, code: &str, message: &str) -> Response {
    json_response(
        status,
        serde_json::to_value(ApiError {
            error: code.to_string(),
            message: message.to_string(),
        })
        .unwrap_or_default(),
    )
}

/// The code the Go server spells for each PartyError, preserved.
fn party_error_response(err: crate::party::PartyError) -> Response {
    json_error(
        StatusCode::from_u16(err.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        &err.code,
        &err.message,
    )
}

fn bad_json(status: StatusCode, msg: &str) -> Response {
    json_error(status, "bad_json", msg)
}

// ---------------------------------------------------------------------------
// REST handlers
// ---------------------------------------------------------------------------

async fn handle_root(State(state): State<Arc<AppState>>) -> Response {
    json_response(
        StatusCode::OK,
        json!({
            "service": "bitchord-listen-together",
            "members": state.store.member_count(),
            "parties": state.store.len(),
            "serverMs": clock::now_ms(),
        }),
    )
}

async fn handle_healthz() -> Response {
    json_response(StatusCode::OK, json!({"ok": true, "serverMs": clock::now_ms()}))
}

async fn handle_time() -> Response {
    json_response(StatusCode::OK, json!({"serverMs": clock::now_ms()}))
}

/// The open apps' heartbeat:
/// `{"id": "<install uuid>", "platform": "android"|"pc"|"browser", "open": true|false}`.
async fn handle_presence(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let cfg = config();
    let ip = client_ip(&headers, None, cfg.trust_proxy);
    if !state.presence_limiter.allow(&ip) {
        return json_error(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Too many presence pings from this address.",
        );
    }
    let raw: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(_) => return bad_json(StatusCode::BAD_REQUEST, "Body must be JSON."),
    };
    let Some(id_str) = raw.get("id").and_then(|v| v.as_str()) else {
        return json_error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_id", "id must be a UUID.");
    };
    let Some(id) = crate::presence::parse_id(id_str) else {
        return json_error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_id", "id must be a UUID.");
    };
    let Some(platform_str) = raw.get("platform").and_then(|v| v.as_str()) else {
        return json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_platform",
            "platform must be android, pc or browser.",
        );
    };
    let Some(platform) = crate::presence::parse_platform(platform_str) else {
        return json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_platform",
            "platform must be android, pc or browser.",
        );
    };
    let Some(open) = raw.get("open").and_then(|v| v.as_bool()) else {
        return json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_open",
            "open must be true or false.",
        );
    };
    // The native apps send no Origin; only the web player does, and only from
    // a named origin. Refusing every other browser stops any web page from
    // making its visitors post made-up installs from their addresses.
    let origin = headers
        .get(http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let browser = platform == Platform::Browser;
    let origin_allowed = origin.is_empty() || cfg.is_allowed_origin(origin);
    if browser == !origin.is_empty() || !origin_allowed {
        return json_error(
            StatusCode::FORBIDDEN,
            "origin_not_allowed",
            "Presence is only accepted from the apps and the web player.",
        );
    }
    if open {
        state.presence_tracker.ping(id, platform, clock::now_ms());
    } else {
        state.presence_tracker.close(id);
    }
    json_response(
        StatusCode::OK,
        json!({"intervalSec": cfg.presence_interval_sec}),
    )
}

async fn handle_live_stats(State(state): State<Arc<AppState>>) -> Response {
    let counts = state.presence_tracker.counts();
    let mut response = Json(counts).into_response();
    response
        .headers_mut()
        .insert("Access-Control-Allow-Origin", "*".parse().unwrap());
    response
        .headers_mut()
        .insert("Cache-Control", "public, max-age=15".parse().unwrap());
    response
}

/// Draws the README's "listening now" badge itself. The geometry copies
/// shields' for-the-badge render byte for byte: a fixed 124.25px label, bold
/// Verdana digits at 8.25px each, 12px padding a side.
async fn handle_live_badge(State(state): State<Arc<AppState>>) -> Response {
    let value = state.presence_tracker.online().to_string();
    let value_width = 8.25 * value.len() as f64 + 24.0;
    let width = 124.25 + value_width;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="28" role="img" aria-label="LISTENING NOW: {value}"><title>LISTENING NOW: {value}</title><g shape-rendering="crispEdges"><rect width="124.25" height="28" fill="#0d1117"/><rect x="124.25" width="{value_width}" height="28" fill="#fb4f67"/></g><g fill="#fff" text-anchor="middle" font-family="Verdana,Geneva,DejaVu Sans,sans-serif" text-rendering="geometricPrecision" font-size="100"><text transform="scale(.1)" x="621.25" y="175" textLength="1002.5">LISTENING NOW</text><text transform="scale(.1)" x="{midpoint}" y="175" textLength="{text_length}" font-weight="bold">{value}</text></g></svg>"##,
        width = width,
        value = value,
        value_width = value_width,
        midpoint = (124.25 + value_width / 2.0) * 10.0,
        text_length = 8.25 * value.len() as f64,
    );
    let mut response = (
        [("Content-Type", "image/svg+xml;charset=utf-8"),
         ("Cache-Control", "no-cache, no-store, must-revalidate, max-age=0")],
        svg,
    )
        .into_response();
    response
        .headers_mut()
        .insert("Access-Control-Allow-Origin", "*".parse().unwrap());
    response
}

async fn handle_create_party(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let cfg = config();
    let ip = client_ip(&headers, None, cfg.trust_proxy);
    if !state.create_limiter.allow(&ip) {
        return json_error(
            StatusCode::TOO_MANY_REQUESTS,
            "create_rate_limited",
            "You can create up to two parties per minute. Please try again shortly.",
        );
    }
    let mut req: JoinRequest = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(_) => return bad_json(StatusCode::BAD_REQUEST, "Body must be JSON."),
    };
    if let Err(msg) = req.validate() {
        return json_error(StatusCode::UNPROCESSABLE_ENTITY, "validation_error", &msg);
    }
    let max_members = req.max_members.unwrap_or(5) as usize;
    let party = match state.store.create(cfg.max_parties, max_members) {
        Ok(p) => p,
        Err(e) => return party_error_response(e),
    };
    // This must be present in the creation response. Waiting for the first
    // WebSocket control can lose the setting before that socket is established.
    if let Some(autoplay) = req.autoplay_enabled {
        party.with(|inner| inner.playback.autoplay_enabled = autoplay);
    }

    let result = party.with(|inner| {
        // A brand-new party has no member for this device yet, so there is
        // nothing to authenticate against; the token is issued by this call.
        inner.join(
            req.user_id.clone(),
            req.device_id.clone(),
            req.display_name.clone(),
            req.avatar_url.clone(),
            "",
        )
    });
    match result {
        Ok(member) => {
            let (you, token) = party.with(|inner| (member.to_wire(), member.token.clone()));
            let snapshot = party.with(|inner| {
                let mut s = inner.to_wire();
                s.code = party.code.clone();
                s
            });
            json_response(
                StatusCode::CREATED,
                json!({
                    "code": party.code,
                    "token": token,
                    "you": you,
                    "party": serde_json::to_value(&snapshot).unwrap(),
                }),
            )
        }
        Err(e) => {
            state.store.drop(&party.code);
            party_error_response(e)
        }
    }
}

async fn handle_join_party(
    State(state): State<Arc<AppState>>,
    Path(code): Path<String>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let mut req: JoinRequest = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(_) => return bad_json(StatusCode::BAD_REQUEST, "Body must be JSON."),
    };
    if let Err(msg) = req.validate() {
        return json_error(StatusCode::UNPROCESSABLE_ENTITY, "validation_error", &msg);
    }
    let party = match state.store.get(&code) {
        Ok(p) => p,
        Err(e) => return party_error_response(e),
    };
    // The credential travels in the Authorization header rather than the
    // body: it is the token this membership was issued, and a device id alone
    // no longer reclaims it.
    let rejoin = parse_bearer_token(&headers).unwrap_or_default();
    let rejoin = parse_bearer_token(&headers).unwrap_or_default();
    let result = party.with(|inner| {
        inner.join(
            req.user_id.clone(),
            req.device_id.clone(),
            req.display_name.clone(),
            req.avatar_url.clone(),
            &rejoin,
        )
    });
    match result {
        Ok(member) => {
            let (you, token) = party.with(|inner| {
                (member.to_wire(), member.token.clone())
            });
            let snapshot = party.with(|inner| {
                let mut s = inner.to_wire();
                s.code = party.code.clone();
                s
            });
            json_response(
                StatusCode::OK,
                json!({"code": party.code, "token": token, "you": you, "party": serde_json::to_value(&snapshot).unwrap()}),
            )
        }
        Err(e) => party_error_response(e),
    }
}

/// Who is in a party, without a token and without joining it. Deliberately
/// unauthenticated: the whole point is to let somebody who has been handed a
/// code see who they would be joining before they commit a device slot to it.
async fn handle_preview_party(
    State(state): State<Arc<AppState>>,
    Path(code): Path<String>,
) -> Response {
    let party = match state.store.get(&code) {
        Ok(p) => p,
        Err(_) => {
            return json_response(
                StatusCode::NOT_FOUND,
                serde_json::to_value(ApiError {
                    error: "no_such_party".into(),
                    message: "No party with that code.".into(),
                })
                .unwrap(),
            )
        }
    };
    let preview = party.with(|inner| {
        let mut members: Vec<&crate::party::Member> = inner.members.values().collect();
        // Joined order, as the snapshot uses.
        members.sort_by_key(|m| m.joined_at_ms);
        let mut host_name = String::new();
        let member_list: Vec<PartyPreviewMember> = members
            .iter()
            .map(|m| {
                if m.is_host {
                    host_name = m.display_name.clone();
                }
                PartyPreviewMember {
                    display_name: m.display_name.clone(),
                    avatar_url: m.avatar_url.clone(),
                    is_host: m.is_host,
                }
            })
            .collect();
        PartyPreview {
            code: party.code.clone(),
            host_name,
            member_count: members.len(),
            max_members: inner.max_members_pub() as u32,
            is_full: members.len() >= inner.max_members_pub(),
            members: member_list,
        }
    });
    json_response(StatusCode::OK, serde_json::to_value(&preview).unwrap())
}

async fn handle_get_party(
    State(state): State<Arc<AppState>>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(token) = parse_bearer_token(&headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "unauthorized", "Missing bearer token.");
    };
    let party = match state.store.get(&code) {
        Ok(p) => p,
        Err(e) => return party_error_response(e),
    };
    let authenticated = party.with(|inner| inner.authenticate(&token).is_ok());
    if !authenticated {
        return json_error(StatusCode::UNAUTHORIZED, "unauthorized", "Bad token.");
    }
    let snapshot = party.with(|inner| {
        let mut s = inner.to_wire();
        s.code = party.code.clone();
        s
    });
    json_response(StatusCode::OK, serde_json::to_value(&snapshot).unwrap())
}

async fn handle_leave_party(
    State(state): State<Arc<AppState>>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(token) = parse_bearer_token(&headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "unauthorized", "Missing bearer token.");
    };
    let party = match state.store.get(&code) {
        Ok(p) => p,
        Err(e) => return party_error_response(e),
    };
    let member_id = party.with(|inner| match inner.authenticate(&token) {
        Ok(m) => {
            let id = m.member_id.clone();
            inner.remove(&id);
            Some(id)
        }
        Err(_) => None,
    });
    let Some(member_id) = member_id else {
        return json_error(StatusCode::UNAUTHORIZED, "unauthorized", "Bad token.");
    };
    // Notify room and drop the leaving member's socket.
    state
        .hub
        .send(
            &party.code,
            &member_id,
            &json!({"type": frames::BYE, "reason": "left"}),
        )
        .await;
    let members_frame = party.with(|inner| members_frame_value(inner, &party.code));
    state.hub.broadcast(&party.code, &members_frame, &member_id).await;
    json_response(StatusCode::OK, json!({"ok": true}))
}

// ---------------------------------------------------------------------------
// Invite landing
// ---------------------------------------------------------------------------

fn request_origin(headers: &HeaderMap) -> String {
    let cfg = config();
    if !cfg.public_origin.is_empty() {
        return cfg.public_origin.clone();
    }
    let mut proto = "http".to_string();
    if cfg.trust_proxy {
        if let Some(forwarded) = headers
            .get("X-Forwarded-Proto")
            .and_then(|v| v.to_str().ok())
        {
            let first = forwarded.split(',').next().unwrap_or("").trim();
            if !first.is_empty() {
                proto = first.to_string();
            }
        }
    }
    let host = headers
        .get(http::header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost");
    format!("{proto}://{host}")
}

/// The invite landing page, ported template and all: the frosted-glass card,
/// the code box, the deep links, and the auto-launch script.
async fn handle_invite_landing(Path(code): Path<String>, headers: HeaderMap) -> Response {
    let normalised = codes::normalise(&code);
    let origin = request_origin(&headers);

    if normalised.len() != codes::CODE_LENGTH || !codes::is_valid(&normalised) {
        let page = invite_page(&code, false, "", "", 0, "", "");
        return (StatusCode::BAD_REQUEST, Html(page)).into_response();
    }

    // Note: the store lookups normalise internally too; `find` is the
    // unauthenticated lookup the Go handler uses.
    let state_store = crate::app_shims::global_store();
    let party = state_store.find(&normalised);
    let Some(party) = party else {
        let page = invite_page(&normalised, false, "", "", 0, "", "");
        return (StatusCode::NOT_FOUND, Html(page)).into_response();
    };

    let (title, artist, count) = party.with(|inner| {
        let (mut t, mut a) = (String::new(), String::new());
        if let Some(track) = &inner.playback.track {
            t = track.title.clone();
            a = track.artist.clone();
        }
        (t, a, inner.members.len())
    });
    let deep_link = format!(
        "bitchord://party/{}?server={}",
        urlencode_path(&normalised),
        urlencode_query(&origin)
    );
    let intent_uri = format!(
        "intent://party/{}?server={}#Intent;scheme=bitchord;end",
        urlencode_path(&normalised),
        urlencode_query(&origin)
    );
    let page = invite_page(&normalised, true, &title, &artist, count, &deep_link, &intent_uri);
    (StatusCode::OK, Html(page)).into_response()
}

fn urlencode_path(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn urlencode_query(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn invite_page(
    code: &str,
    active: bool,
    song_title: &str,
    song_artist: &str,
    member_count: usize,
    deep_link: &str,
    intent_uri: &str,
) -> String {
    let code = escape_html(code);
    let song_title = escape_html(song_title);
    let song_artist = escape_html(song_artist);
    let now_playing = if !song_title.is_empty() {
        format!(r#"<div class="now-playing">&#127925; {song_title} - {song_artist}</div>"#)
    } else {
        String::new()
    };
    let body = if active {
        format!(
            r#"<div class="badge"><span class="badge-dot"></span><span>Listen Together &bull; {member_count} in party</span></div>
            <h1>Join the Music Party</h1>
            <p class="subtitle">Opening BitChord to sync playback in real time.</p>
            <div class="code-box">
                <div class="code-label">Party Code</div>
                <div class="code-val">{code}</div>
                {now_playing}
            </div>
            <a id="joinBtn" href="{intent_uri}" class="btn">Join Party in BitChord</a>
            <p class="footer-note">
                Didn&#8217;t open automatically? Tap the button above.<br>
                Don't have BitChord yet? <a href="https://github.com/kushagrasinghx/BitChord/releases" target="_blank" rel="noopener">Download it here</a>.
            </p>
            <script>
                var intentUri = {intent_json};
                var deepLink = {deep_json};
                function launch() {{
                    if (/Android/i.test(navigator.userAgent)) {{
                        window.location.href = intentUri;
                    }} else {{
                        window.location.href = deepLink;
                    }}
                }}
                setTimeout(launch, 100);
            </script>"#,
            member_count = member_count,
            code = code,
            now_playing = now_playing,
            intent_uri = escape_html(intent_uri),
            intent_json = serde_json::to_string(intent_uri).unwrap(),
            deep_json = serde_json::to_string(deep_link).unwrap(),
        )
    } else {
        format!(
            r#"<div class="badge"><span class="badge-dot offline"></span><span>Party Inactive</span></div>
            <h1>Party Not Found</h1>
            <p class="subtitle">This party code has expired or does not exist on this server.</p>
            <div class="code-box">
                <div class="code-label">Party Code</div>
                <div class="code-val" style="color: #a1a1aa;">{code}</div>
            </div>
            <p class="footer-note">
                Please ask the host for a new invite link or check your server configuration.
            </p>"#,
            code = code,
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
        .badge-dot {{ width: 8px; height: 8px; background: #00e676; border-radius: 50%; box-shadow: 0 0 8px #00e676; }}
        .badge-dot.offline {{ background: #ff5252; box-shadow: 0 0 8px #ff5252; }}
        h1 {{ font-size: 24px; font-weight: 700; margin-bottom: 8px; letter-spacing: -0.5px; }}
        .subtitle {{ color: #9e9ea7; font-size: 15px; line-height: 1.5; margin-bottom: 28px; }}
        .code-box {{
            background: rgba(255, 255, 255, 0.04);
            border: 1px solid rgba(255, 255, 255, 0.1);
            border-radius: 18px;
            padding: 16px 20px;
            margin-bottom: 28px;
        }}
        .code-label {{ font-size: 12px; color: #71717a; text-transform: uppercase; letter-spacing: 1.5px; margin-bottom: 6px; }}
        .code-val {{
            font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
            font-size: 32px; font-weight: 800; letter-spacing: 6px; color: #ffffff;
        }}
        .now-playing {{ font-size: 14px; color: #d1d1d6; margin-top: 10px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }}
        .btn {{
            display: block; width: 100%; padding: 16px 24px;
            background: linear-gradient(135deg, #7c4dff 0%, #3d5afe 100%);
            color: #ffffff; font-size: 16px; font-weight: 600; text-decoration: none;
            border-radius: 16px; border: none; cursor: pointer;
            transition: transform 0.15s ease, opacity 0.15s ease;
            box-shadow: 0 8px 24px rgba(124, 77, 255, 0.35);
        }}
        .btn:hover {{ transform: translateY(-1px); opacity: 0.95; }}
        .btn:active {{ transform: scale(0.98); }}
        .footer-note {{ margin-top: 24px; font-size: 13px; color: #71717a; line-height: 1.5; }}
        .footer-note a {{ color: #b388ff; text-decoration: none; }}
        .footer-note a:hover {{ text-decoration: underline; }}
    </style>
</head>
<body>
    <div class="container">
        {body}
    </div>
</body>
</html>"#,
        code = code,
        body = body,
    )
}

// ---------------------------------------------------------------------------
// WebSocket
// ---------------------------------------------------------------------------

fn state_frame(inner: &crate::party::PartyInner, code: &str) -> Value {
    json!({
        "type": frames::STATE,
        "playback": party_playback_wire(inner),
        "serverMs": clock::now_ms(),
        "_code": code,
    })
}

fn party_playback_wire(inner: &crate::party::PartyInner) -> Value {
    serde_json::to_value(inner.playback.to_wire(clock::now_ms())).unwrap()
}

fn queue_frame_value(inner: &crate::party::PartyInner) -> Value {
    let q = inner.playback.queue_to_wire();
    json!({"type": frames::QUEUE, "queue": q, "serverMs": clock::now_ms()})
}

fn members_frame_value(inner: &crate::party::PartyInner, code: &str) -> Value {
    let mut members: Vec<&crate::party::Member> = inner.members.values().collect();
    members.sort_by_key(|m| m.joined_at_ms);
    let wire: Vec<Value> = members
        .iter()
        .map(|m| serde_json::to_value(m.to_wire()).unwrap())
        .collect();
    json!({
        "type": frames::MEMBERS,
        "members": wire,
        "maxMembers": inner.max_members_pub(),
        "hostOnlyControl": inner.host_only_control_pub(),
        "serverMs": clock::now_ms(),
        "_code": code,
    })
}

/// The frame the read loop dispatches on.
#[derive(Debug)]
enum Incoming {
    Ping { client_ms: Option<Value> },
    Sync,
    SyncQueue,
    Report { position_ms: Option<f64>, is_playing: bool },
    Control { action: String, frame: Value },
}

async fn handle_websocket(
    State(state): State<Arc<AppState>>,
    Path(code): Path<String>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(token) = parse_socket_token(&headers) else {
        return (StatusCode::UNAUTHORIZED, "missing token").into_response();
    };
    let party = match state.store.get(&code) {
        Ok(p) => p,
        Err(_) => return (StatusCode::NOT_FOUND, "no such party").into_response(),
    };
    let member_id: Option<String> = party.with(|inner| match inner.authenticate(&token) {
        Ok(m) => Some(m.member_id.clone()),
        Err(_) => None,
    });
    let Some(member_id) = member_id else {
        return (StatusCode::UNAUTHORIZED, "bad token").into_response();
    };

    // Origin check: native clients send none; browsers must be named.
    let origin = headers
        .get(http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let cfg = config();
    if !origin.is_empty() && !cfg.is_allowed_origin(origin) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }

    ws.on_upgrade(move |socket| {
        let (conn, mut rx) = crate::hub::SafeConn::new();
        party.with(|inner| inner.mark_connected(&member_id, true));
        state.hub.attach(&party.code, &member_id, conn);

        // Welcome frame.
        let welcome = party.with(|inner| {
            let mut snapshot = inner.to_wire();
            snapshot.code = party.code.clone();
            let you = inner
                .members
                .get(&member_id)
                .map(|m| m.to_wire())
                .unwrap_or_default();
            json!({
                "type": frames::WELCOME,
                "you": you,
                "party": snapshot,
                "serverMs": clock::now_ms(),
            })
        });
        let members_f = party.with(|inner| members_frame_value(inner, &party.code));

        let state2 = state.clone();
        let party2 = party.clone();
        let member2 = member_id.clone();
        async move {
            // Read loop and writer task.
            let (mut sender, mut receiver) = socket.split();
            use futures_util::{SinkExt, StreamExt};

            // Spawn the writer: everything from SafeConn's channel goes out.
            let (tx_out, mut rx_out) = tokio::sync::mpsc::channel::<Message>(64);
            tokio::spawn(async move {
                while let Some(msg) = rx_out.recv().await {
                    if sender.send(msg).await.is_err() {
                        break;
                    }
                }
                let _ = sender.close().await;
            });

            // Forward SafeConn messages to the socket writer.
            let writer_tx = tx_out.clone();
            let forward = tokio::spawn(async move {
                while let Some(msg) = rx.recv().await {
                    if writer_tx.send(msg).await.is_err() {
                        break;
                    }
                }
            });

            // Welcome + members broadcast.
            crate::app_shims::forwarding::forward_json(&tx_out, &welcome).await;
            state2.hub.broadcast(&party2.code, &members_f, "").await;

            let mut read_buf = String::new();
            while let Some(Ok(msg)) = receiver.next().await {
                let text = match msg {
                    Message::Text(t) => t.to_string(),
                    Message::Binary(b) => String::from_utf8_lossy(&b).to_string(),
                    Message::Close(_) => break,
                    _ => continue,
                };
                read_buf = text;
                let raw: Value = match serde_json::from_str(&read_buf) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                if raw.get("type").and_then(|v| v.as_str()).is_none() {
                    continue;
                }
                let reply = handle_socket_frame(
                    &state2,
                    &party2,
                    &member2,
                    raw,
                )
                .await;
                if let Some(frame) = reply.to_sender {
                    crate::app_shims::forwarding::forward_json(&tx_out, &frame).await;
                }
            }

            // Detach path: the socket is gone; hold the membership through the
            // grace period and tell the room.
            forward.abort();
            state2.hub.detach(&party2.code, &member2);
            party2.with(|inner| inner.mark_connected(&member2, false));
            let m_frame = party2.with(|inner| members_frame_value(inner, &party2.code));
            state2.hub.broadcast(&party2.code, &m_frame, "").await;
        }
    })
}

struct SocketReply {
    to_sender: Option<Value>,
}

async fn handle_socket_frame(
    state: &AppState,
    party: &std::sync::Arc<crate::party::Party>,
    member_id: &str,
    raw: Value,
) -> SocketReply {
    let kind = raw.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if kind.is_empty() {
        return SocketReply { to_sender: None };
    }

    // Frame budget first: ping/sync frames cannot bypass the control limit.
    let budget_ok = party.with(|inner| {
        let Some(member) = inner.members.get_mut(member_id) else {
            return false;
        };
        let (mut budget, mut at, now) = (member.frame_budget, member.frame_budget_at_ms, clock::now_ms());
        let allowed = crate::party::spend_budget(&mut budget, &mut at, now, config().frame_rate_per_second);
        member.frame_budget = budget;
        member.frame_budget_at_ms = at;
        allowed
    });
    if !budget_ok {
        return SocketReply {
            to_sender: Some(json!({
                "type": frames::ERROR,
                "error": "rate_limited",
                "message": "Too many messages at once.",
            })),
        };
    }

    party.with(|inner| {
        if let Some(m) = inner.members.get_mut(member_id) {
            m.last_seen_ms = clock::now_ms();
        }
    });

    match kind {
        "ping" => SocketReply {
            to_sender: Some(json!({
                "type": frames::PONG,
                "clientMs": raw.get("clientMs").cloned().unwrap_or(Value::Null),
                "serverMs": clock::now_ms(),
            })),
        },
        "sync" => {
            let frame = party.with(|inner| state_frame(inner, &party.code));
            SocketReply {
                to_sender: Some(strip_code(frame)),
            }
        }
        "syncQueue" => {
            let frame = party.with(|inner| queue_frame_value(inner));
            SocketReply {
                to_sender: Some(frame),
            }
        }
        "report" => {
            // Playhead position report from the client, for monitoring only.
            let pos = raw.get("positionMs").and_then(|v| v.as_f64());
            let playing = party.with(|inner| inner.playback.is_playing);
            if let Some(pos) = pos {
                if playing {
                    let drift = pos as i64
                        - party.with(|inner| inner.playback.position_at(clock::now_ms()));
                    if drift > 1500 || drift < -1500 {
                        eprintln!(
                            "party {}: member {} drifted {drift}ms",
                            party.code, member_id
                        );
                    }
                }
            }
            SocketReply { to_sender: None }
        }
        "control" => {
            let action = raw
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let control_ok = party.with(|inner| {
                let Some(member) = inner.members.get_mut(member_id) else {
                    return false;
                };
                let (mut budget, mut at, now) = (member.control_budget, member.control_budget_at_ms, clock::now_ms());
                let allowed = crate::party::spend_budget(&mut budget, &mut at, now, config().control_rate_per_second);
                member.control_budget = budget;
                member.control_budget_at_ms = at;
                allowed
            });
            if !control_ok {
                return SocketReply {
                    to_sender: Some(json!({
                        "type": frames::ERROR,
                        "error": "rate_limited",
                        "message": "Too many controls at once.",
                    })),
                };
            }
            let queue_before = party.with(|inner| inner.playback.queue_seq);
            let outcome = apply_control(state, party, member_id, &action, &raw).await;
            match outcome {
                Ok(()) => {
                    party.with(|inner| inner.touch_pub());
                    let queue_changed =
                        party.with(|inner| inner.playback.queue_seq) != queue_before;
                    if queue_changed {
                        let qf = party.with(|inner| queue_frame_value(inner));
                        state.hub.broadcast(&party.code, &qf, "").await;
                    }
                    let sf = party.with(|inner| state_frame(inner, &party.code));
                    state
                        .hub
                        .broadcast(&party.code, &strip_code(sf), "")
                        .await;
                    if matches!(
                        action.as_str(),
                        actions::KICK | actions::SET_MAX_MEMBERS | actions::SET_HOST_ONLY_CONTROL
                    ) {
                        let mf = party.with(|inner| members_frame_value(inner, &party.code));
                        state.hub.broadcast(&party.code, &mf, "").await;
                    }
                    let af = activity_frame(member_id, &action, &raw, party);
                    state.hub.broadcast(&party.code, &af, "").await;
                    SocketReply { to_sender: None }
                }
                Err((code, message)) => SocketReply {
                    to_sender: Some(json!({
                        "type": frames::ERROR,
                        "error": code,
                        "message": message,
                    })),
                },
            }
        }
        _ => SocketReply { to_sender: None },
    }
}

fn strip_code(mut frame: Value) -> Value {
    if let Some(obj) = frame.as_object_mut() {
        obj.remove("_code");
    }
    frame
}

fn activity_frame(member_id: &str, action: &str, raw: &Value, party: &std::sync::Arc<crate::party::Party>) -> Value {
    let track_title = |raw: &Value| -> String {
        raw.get("track")
            .and_then(|t| t.get("title"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let detail = match action {
        "setTrack" => track_title(raw),
        "queueAdd" => {
            let count = raw
                .get("tracks")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .or_else(|| raw.get("track").map(|_| 1))
                .unwrap_or(0);
            if count == 1 {
                track_title(raw)
            } else {
                format!("{count} tracks")
            }
        }
        _ => String::new(),
    };
    let by = party.with(|inner| {
        inner
            .members
            .get(member_id)
            .map(|m| m.display_name.clone())
            .unwrap_or_default()
    });
    json!({
        "type": frames::ACTIVITY,
        "action": action,
        "by": by,
        "atMs": clock::now_ms(),
        "detail": detail,
    })
}

/// Applies one control action under the party lock; broadcasts are the
/// caller's job, exactly as in the Go handler.
async fn apply_control(
    state: &AppState,
    party: &std::sync::Arc<crate::party::Party>,
    member_id: &str,
    action: &str,
    frame: &Value,
) -> Result<(), (String, String)> {
    // Enforced here rather than left to the clients: this is what actually
    // stops a listener's device — a stale build, a backgrounded one still
    // echoing an old intent — from moving the music for everybody.
    let may = party.with(|inner| {
        inner
            .members
            .get(member_id)
            .map(|m| inner.may_control(m))
            .unwrap_or(false)
    });
    if control_action(action) && !may {
        return Err((
            "host_only".into(),
            "Only the host can control the music in this party.".into(),
        ));
    }
    let pos = frame.get("positionMs").and_then(|v| v.as_f64()).map(|p| p as i64);

    match action {
        actions::PLAY => {
            party.with(|inner| inner.playback.play(Some(member_id), pos));
            Ok(())
        }
        actions::PAUSE => {
            party.with(|inner| inner.playback.pause(Some(member_id), pos));
            Ok(())
        }
        actions::SEEK => {
            let Some(pos) = pos else {
                return Err(("missing_position".into(), "seek requires positionMs".into()));
            };
            party.with(|inner| inner.playback.seek(Some(member_id), pos));
            Ok(())
        }
        actions::SET_TRACK => {
            let track = frame.get("track").and_then(track_from_wire).ok_or_else(|| {
                ("invalid_track".to_string(), "Track must include videoId".to_string())
            })?;
            let is_playing = frame.get("isPlaying").and_then(|v| v.as_bool()).unwrap_or(true);
            let queue_index = frame.get("queueIndex").and_then(|v| v.as_f64()).map(|v| v as i64);
            let name = party.with(|inner| {
                inner
                    .members
                    .get(member_id)
                    .map(|m| m.display_name.clone())
            });
            party.with(|inner| {
                inner.playback.set_track(
                    Some(member_id),
                    track,
                    pos.unwrap_or(0),
                    is_playing,
                    queue_index,
                    name.as_deref(),
                )
            });
            Ok(())
        }
        actions::SET_QUEUE => {
            let items: Vec<crate::party::Track> = frame
                .get("queue")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(track_from_wire).collect())
                .unwrap_or_default();
            let q_idx = frame
                .get("queueIndex")
                .and_then(|v| v.as_f64())
                .map(|v| v as i64)
                .unwrap_or(-1);
            party.with(|inner| inner.playback.set_queue(Some(member_id), items, q_idx));
            Ok(())
        }
        actions::QUEUE_ADD => {
            let mut to_add: Vec<crate::party::Track> = Vec::new();
            if let Some(single) = frame.get("track").and_then(track_from_wire) {
                to_add.push(single);
            } else if let Some(arr) = frame.get("tracks").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(t) = track_from_wire(item) {
                        to_add.push(t);
                    }
                }
            }
            let play_next = frame.get("playNext").and_then(|v| v.as_bool()).unwrap_or(false);
            let err = party.with(|inner| inner.playback.add_upcoming(Some(member_id), to_add, play_next).err());
            if let Some(e) = err {
                return Err((e.code, e.message));
            }
            Ok(())
        }
        actions::QUEUE_REMOVE => {
            let mut video_id = frame
                .get("videoId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if video_id.is_empty() {
                if let Some(idx) = frame.get("index").and_then(|v| v.as_f64()) {
                    video_id = party.with(|inner| {
                        inner
                            .playback
                            .queue
                            .get(idx as usize)
                            .map(|t| t.video_id.clone())
                            .unwrap_or_default()
                    });
                }
            }
            if video_id.is_empty() {
                return Err((
                    "missing_track".into(),
                    "queueRemove requires videoId or index".into(),
                ));
            }
            let removed = party.with(|inner| inner.playback.remove_upcoming(Some(member_id), &video_id));
            if !removed {
                return Err(("not_found".into(), "Track is not in the upcoming queue".into()));
            }
            Ok(())
        }
        actions::QUEUE_CLEAR => {
            let cleared = party.with(|inner| inner.playback.clear_upcoming(Some(member_id)));
            if !cleared {
                return Err(("no_upcoming".into(), "No upcoming tracks to clear".into()));
            }
            Ok(())
        }
        actions::QUEUE_MOVE => {
            let (Some(from), Some(to)) = (
                frame.get("fromIndex").and_then(|v| v.as_f64()),
                frame.get("toIndex").and_then(|v| v.as_f64()),
            ) else {
                return Err((
                    "missing_indices".into(),
                    "queueMove requires fromIndex and toIndex".into(),
                ));
            };
            let video_id = frame
                .get("videoId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let moved = party.with(|inner| {
                inner
                    .playback
                    .move_upcoming(Some(member_id), from as i64, to as i64, &video_id)
            });
            if !moved {
                return Err(("invalid_move".into(), "Invalid queue move indices".into()));
            }
            Ok(())
        }
        actions::NEXT => {
            let name = party.with(|inner| {
                inner.members.get(member_id).map(|m| m.display_name.clone())
            });
            let ok = party.with(|inner| inner.playback.step(Some(member_id), 1, name.as_deref()));
            if !ok {
                return Err(("end_of_queue".into(), "Already at the end of the queue.".into()));
            }
            Ok(())
        }
        actions::PREVIOUS => {
            let name = party.with(|inner| {
                inner.members.get(member_id).map(|m| m.display_name.clone())
            });
            let ok = party.with(|inner| inner.playback.step(Some(member_id), -1, name.as_deref()));
            if !ok {
                return Err((
                    "start_of_queue".into(),
                    "Already at the beginning of the queue.".into(),
                ));
            }
            Ok(())
        }
        actions::SET_MAX_MEMBERS => {
            let Some(value) = frame.get("maxMembers").and_then(|v| v.as_f64()) else {
                return Err((
                    "invalid_capacity".into(),
                    "Choose a party size between 2 and 10.".into(),
                ));
            };
            let member = party.with(|inner| inner.members.get(member_id).cloned());
            let Some(member) = member else {
                return Err(("host_only".into(), "Not a member.".into()));
            };
            let res = party.with(|inner| inner.set_max_members(&member, value as usize));
            res.map_err(|e| (e.code, e.message))
        }
        actions::SET_AUTOPLAY => {
            let Some(enabled) = frame.get("enabled").and_then(|v| v.as_bool()) else {
                return Err((
                    "invalid_autoplay".into(),
                    "AutoPlay must be enabled or disabled.".into(),
                ));
            };
            party.with(|inner| inner.playback.set_autoplay(Some(member_id), enabled));
            Ok(())
        }
        actions::SET_HOST_ONLY_CONTROL => {
            let Some(enabled) = frame.get("enabled").and_then(|v| v.as_bool()) else {
                return Err((
                    "invalid_control_policy".into(),
                    "Host-only control must be enabled or disabled.".into(),
                ));
            };
            let member = party.with(|inner| inner.members.get(member_id).cloned());
            let Some(member) = member else {
                return Err(("host_only".into(), "Not a member.".into()));
            };
            let res = party.with(|inner| inner.set_host_only_control(&member, enabled));
            res.map_err(|e| (e.code, e.message))
        }
        actions::KICK => {
            let target = frame
                .get("memberId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let is_host = party.with(|inner| {
                inner
                    .members
                    .get(member_id)
                    .map(|m| m.is_host)
                    .unwrap_or(false)
            });
            if !is_host {
                return Err(("host_only".into(), "Only the host can remove listeners.".into()));
            }
            if target.is_empty() || target == member_id {
                return Err((
                    "invalid_member".into(),
                    "Choose another listener to remove.".into(),
                ));
            }
            let removed = party.with(|inner| inner.remove(&target));
            if removed.is_none() {
                return Err((
                    "not_found".into(),
                    "That listener is no longer in this party.".into(),
                ));
            }
            // The server holds no grudge — a removed device may rejoin — but
            // the reason lets a client shut its own door.
            state
                .hub
                .send(
                    &party.code,
                    &target,
                    &json!({
                        "type": frames::BYE,
                        "reason": "kicked",
                        "message": "The host removed you from this party.",
                    }),
                )
                .await;
            state.hub.close_member(&party.code, &target).await;
            Ok(())
        }
        unknown => Err((
            "unknown_action".into(),
            format!("Unknown control action '{unknown}'"),
        )),
    }
}
