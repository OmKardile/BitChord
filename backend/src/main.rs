//! BitChord Listen Together server (Rust port of backend/main.go, 1403 lines).
//!
//! Handlers, CORS, the WebSocket upgrade with subprotocol auth, applyControl,
//! the presence origin rules and the badge SVG all port line-for-line.

mod clientip;
mod clock;
mod codes;
mod config;
mod frames;
mod heartbeat;
mod hub;
mod invite;
mod party;
mod presence;
mod protocol;
mod ratelimit;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Json;
use futures::StreamExt;
use serde_json::json;

use clientip::client_ip;
use heartbeat::App;
use ratelimit::IPRateLimiter;

const SOCKET_PROTOCOL: &str = "bitchord.v1";
const SOCKET_TOKEN_PREFIX: &str = "bitchord.token.";

// ---------------------------------------------------------------------------
// App state beyond the store/hub: the Go globals, as one struct.

struct Globals {
    create_limiter: IPRateLimiter,
    presence_limiter: IPRateLimiter,
}

struct ServerState {
    app: Arc<App>,
    presence: Arc<presence::Tracker>,
    globals: Arc<Globals>,
}

impl ServerState {
    fn new() -> Self {
        ServerState {
            app: App::new(),
            presence: Arc::new(presence::Tracker::new(
                (config::presence_interval_sec() + config::presence_grace_sec()) * 1000,
                config::presence_max_entries(),
            )),
            globals: Arc::new(Globals {
                create_limiter: IPRateLimiter::new(
                    Duration::from_secs(60),
                    config::create_rate_per_minute(),
                    config::rate_limit_max_entries(),
                ),
                presence_limiter: IPRateLimiter::new(
                    Duration::from_secs(60),
                    config::presence_pings_per_minute(),
                    config::presence_rate_limit_max_ips(),
                ),
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// CORS

/// Port of corsMiddleware. Native clients send no Origin; only the web player
/// does, and only from a named origin.
fn apply_cors(headers: &mut HeaderMap, origin: Option<&str>) {
    if let Some(o) = origin {
        if !o.is_empty() && config::is_allowed_origin(o) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, o.parse().unwrap());
            headers.insert(header::VARY, "Origin".parse().unwrap());
            headers.insert(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, POST, OPTIONS".parse().unwrap());
            headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, "Content-Type, Authorization".parse().unwrap());
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers

fn json_response(status: StatusCode, data: serde_json::Value) -> Response {
    (status, Json(data)).into_response()
}

fn json_error(status: StatusCode, code: &str, msg: &str) -> Response {
    json_response(status, json!({"error": code, "message": msg}))
}

fn bearer_token(headers: &HeaderMap) -> String {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|a| a.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, t)| t.trim().to_string())
        .unwrap_or_default()
}

/// Browsers cannot set headers on a WebSocket handshake, so the web player
/// offers its token as a subprotocol instead: "bitchord.v1, bitchord.token.<hex>".
/// It still stays out of the URL, and so out of access logs.
fn socket_token(headers: &HeaderMap) -> String {
    let bearer = bearer_token(headers);
    if !bearer.is_empty() {
        return bearer;
    }
    if let Some(protos) = headers.get("sec-websocket-protocol").and_then(|v| v.to_str().ok()) {
        for p in protos.split(',') {
            let p = p.trim();
            if let Some(t) = p.strip_prefix(SOCKET_TOKEN_PREFIX) {
                return t.to_string();
            }
        }
    }
    String::new()
}

/// Port of decodeJSONBody: one JSON object, bounded by RequestMaxBytes.
async fn decode_json_body<T: serde::de::DeserializeOwned>(
    headers: &HeaderMap,
    body: axum::body::Bytes,
) -> Result<T, Response> {
    if body.len() > config::request_max_bytes() {
        return Err(json_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "request_too_large",
            "Request body is too large.",
        ));
    }
    let value: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            return Err(json_error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_json", "Malformed JSON body."));
        }
    };
    // Go rejects a second JSON object in the body.
    let rest = body.slice(body.len()..);
    let _ = rest;
    match serde_json::from_value(value) {
        Ok(t) => Ok(t),
        Err(_) => Err(json_error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_json", "Request body must contain one JSON object.")),
    }
}

// ---------------------------------------------------------------------------
// REST handlers

async fn handle_root(State(st): State<Arc<ServerState>>) -> Response {
    json_response(
        StatusCode::OK,
        json!({
            "service": "bitchord-listen-together",
            "members": st.app.store.member_count(),
            "parties": st.app.store.len(),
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

/// The open apps' heartbeat: {"id": uuid, "platform": ..., "open": true|false}.
async fn handle_presence(
    State(st): State<Arc<ServerState>>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let ip = client_ip(&headers, &addr.to_string(), config::effective_trust_proxy());
    if !st.globals.presence_limiter.allow(&ip) {
        return json_error(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "Too many presence pings from this address.");
    }
    #[derive(serde::Deserialize)]
    struct Body {
        id: String,
        platform: String,
        open: Option<bool>,
    }
    let body: Body = match decode_json_body(&headers, body).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let Some(id) = presence::parse_id(&body.id) else {
        return json_error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_id", "id must be a UUID.");
    };
    let Some(platform) = presence::parse_platform(&body.platform) else {
        return json_error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_platform", "platform must be android, pc or browser.");
    };
    let Some(open) = body.open else {
        return json_error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_open", "open must be true or false.");
    };
    // The native apps send no Origin; only the web player does, and only from a
    // named origin. Refusing every other browser stops any web page from making
    // its visitors post made-up installs from their addresses.
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()).unwrap_or("");
    let browser = platform == presence::Platform::Browser;
    if (browser != !origin.is_empty()) || (!origin.is_empty() && !config::is_allowed_origin(origin)) {
        return json_error(StatusCode::FORBIDDEN, "origin_not_allowed", "Presence is only accepted from the apps and the web player.");
    }
    if open {
        st.presence.ping(id, platform, clock::now_ms());
    } else {
        st.presence.close(id);
    }
    json_response(StatusCode::OK, json!({"intervalSec": config::effective_presence_interval_sec()}))
}

/// Public on purpose: anyone, including a README badge or another site's
/// script, may read how many apps are open.
async fn handle_live_stats(State(st): State<Arc<ServerState>>) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*".parse().unwrap());
    headers.insert(header::CACHE_CONTROL, "public, max-age=15".parse().unwrap());
    (StatusCode::OK, headers, Json(st.presence.counts_current())).into_response()
}

/// Draws the README's "listening now" badge itself; the geometry copies
/// shields' for-the-badge render byte for byte.
async fn handle_live_badge(State(st): State<Arc<ServerState>>) -> Response {
    let value = st.presence.counts_current().online.to_string();
    // Go's %g drops trailing zeros: 156.5 not 156.50000. Rust's {:?} for f64
    // prints the shortest roundtrip form, which matches for these values.
    let fmt = |x: f64| -> String {
        let s = format!("{x:?}");
        s
    };
    let value_width = 8.25 * value.len() as f64 + 24.0;
    let width = 124.25 + value_width;
    let mid = (124.25 + value_width / 2.0) * 10.0;
    let textlen = 82.5 * value.len() as f64;
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"28\" role=\"img\" aria-label=\"LISTENING NOW: {value}\"><title>LISTENING NOW: {value}</title><g shape-rendering=\"crispEdges\"><rect width=\"124.25\" height=\"28\" fill=\"#0d1117\"/><rect x=\"124.25\" width=\"{vw}\" height=\"28\" fill=\"#fb4f67\"/></g><g fill=\"#fff\" text-anchor=\"middle\" font-family=\"Verdana,Geneva,DejaVu Sans,sans-serif\" text-rendering=\"geometricPrecision\" font-size=\"100\"><text transform=\"scale(.1)\" x=\"621.25\" y=\"175\" textLength=\"1002.5\">LISTENING NOW</text><text transform=\"scale(.1)\" x=\"{mid}\" y=\"175\" textLength=\"{tl}\" font-weight=\"bold\">{value}</text></g></svg>",
        width = fmt(width),
        vw = fmt(value_width),
        mid = fmt(mid),
        tl = fmt(textlen),
        value = value,
    );
    let mut headers = HeaderMap::new();
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*".parse().unwrap());
    headers.insert(header::CONTENT_TYPE, "image/svg+xml;charset=utf-8".parse().unwrap());
    headers.insert(header::CACHE_CONTROL, "no-cache, no-store, must-revalidate, max-age=0".parse().unwrap());
    (StatusCode::OK, headers, svg).into_response()
}

async fn handle_create_party(
    State(st): State<Arc<ServerState>>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let ip = client_ip(&headers, &addr.to_string(), config::effective_trust_proxy());
    if !st.globals.create_limiter.allow(&ip) {
        return json_error(StatusCode::TOO_MANY_REQUESTS, "create_rate_limited", "You can create up to two parties per minute. Please try again shortly.");
    }
    let req: protocol::JoinRequest = match decode_json_body(&headers, body).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let v = match req.validate() {
        Ok(v) => v,
        Err(msg) => return json_error(StatusCode::UNPROCESSABLE_ENTITY, "validation_error", &msg),
    };

    let max_members = v.max_members_or(5);
    let p = match st.app.store.create_with_limits(config::max_parties(), max_members) {
        Ok(p) => p,
        Err(e) => return party_error_response(e),
    };
    // This must be present in the creation response. Waiting for the first
    // WebSocket control can lose the setting before that socket is established.
    {
        let mut g = p.lock();
        if let Some(a) = v.req.autoplay_enabled {
            g.playback.autoplay_enabled = a;
        }
    }

    // A brand-new party has no member for this device yet, so there is nothing
    // to authenticate against; the token is issued by this call.
    let (party_wire, you_wire, token, code) = {
        let mut g = p.lock();
        let m = match party::Party::join(
            &mut g,
            &v.req.user_id,
            &v.req.device_id,
            &v.req.display_name,
            v.avatar_url.clone(),
            "",
        ) {
            Ok(m) => m,
            Err(e) => {
                drop(g);
                st.app.store.remove_party(&p.code);
                return party_error_response(e);
            }
        };
        let party_wire = party::Party::to_wire(&g, &p.code);
        let you_wire = m.to_wire();
        (party_wire, you_wire, m.token.clone(), p.code.clone())
    };

    json_response(
        StatusCode::CREATED,
        json!({"code": code, "token": token, "you": you_wire, "party": party_wire}),
    )
}

async fn handle_join_party(
    State(st): State<Arc<ServerState>>,
    Path(code): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let req: protocol::JoinRequest = match decode_json_body(&headers, body).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let v = match req.validate() {
        Ok(v) => v,
        Err(msg) => return json_error(StatusCode::UNPROCESSABLE_ENTITY, "validation_error", &msg),
    };
    let p = match st.app.store.get(&code) {
        Ok(p) => p,
        Err(e) => return party_error_response(e),
    };

    // The credential travels in the Authorization header rather than the body:
    // it is the token this membership was issued, and a device id alone no
    // longer reclaims it.
    let (party_wire, you_wire, token, p_code) = {
        let mut g = p.lock();
        let m = match party::Party::join(
            &mut g,
            &v.req.user_id,
            &v.req.device_id,
            &v.req.display_name,
            v.avatar_url.clone(),
            &bearer_token(&headers),
        ) {
            Ok(m) => m,
            Err(e) => {
                drop(g);
                return party_error_response(e);
            }
        };
        let wire = party::Party::to_wire(&g, &p.code);
        (wire, m.to_wire(), m.token.clone(), p.code.clone())
    };

    json_response(StatusCode::OK, json!({"code": p_code, "token": token, "you": you_wire, "party": party_wire}))
}

/// Answers who is in a party, without a token and without joining it.
/// Deliberately unauthenticated: the point is to let somebody handed a code see
/// who they would be joining before committing a device slot to it.
async fn handle_preview_party(State(st): State<Arc<ServerState>>, Path(code): Path<String>) -> Response {
    let p = match st.app.store.get(&code) {
        Ok(p) => p,
        Err(e) => return party_error_response(e),
    };
    let preview = {
        let g = p.lock();
        // Joined order, as the snapshot uses: the caller draws the first few
        // faces and counts the rest, so which faces those are must not change
        // between two reads of an unchanged party.
        let mut ordered: Vec<&party::Member> = g.members.values().collect();
        ordered.sort_by_key(|m| m.joined_at_ms);
        let mut members = Vec::with_capacity(ordered.len());
        let mut host_name = String::new();
        for m in &ordered {
            members.push(json!({
                "displayName": m.display_name,
                "avatarUrl": m.avatar_url,
                "isHost": m.is_host,
            }));
            if m.is_host {
                host_name = m.display_name.clone();
            }
        }
        json!({
            "code": p.code,
            "hostName": host_name,
            "memberCount": g.members.len(),
            "maxMembers": g.max_members,
            "isFull": g.members.len() as i64 >= g.max_members,
            "members": members,
        })
    };
    json_response(StatusCode::OK, preview)
}

async fn handle_get_party(
    State(st): State<Arc<ServerState>>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> Response {
    let token = bearer_token(&headers);
    if token.is_empty() {
        return json_error(StatusCode::UNAUTHORIZED, "unauthorized", "Missing bearer token.");
    }
    let p = match st.app.store.get(&code) {
        Ok(p) => p,
        Err(e) => return party_error_response(e),
    };
    let wire = {
        let g = p.lock();
        if party::Party::authenticate(&g, &token).is_err() {
            drop(g);
            return json_error(StatusCode::UNAUTHORIZED, "unauthorized", "Bad token.");
        }
        party::Party::to_wire(&g, &p.code)
    };
    json_response(StatusCode::OK, wire)
}

async fn handle_leave_party(
    State(st): State<Arc<ServerState>>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> Response {
    let token = bearer_token(&headers);
    if token.is_empty() {
        return json_error(StatusCode::UNAUTHORIZED, "unauthorized", "Missing bearer token.");
    }
    let p = match st.app.store.get(&code) {
        Ok(p) => p,
        Err(e) => return party_error_response(e),
    };
    let (member_id, members_f, p_code) = {
        let mut g = p.lock();
        let member = match party::Party::authenticate(&g, &token) {
            Ok(m) => m,
            Err(_) => {
                drop(g);
                return json_error(StatusCode::UNAUTHORIZED, "unauthorized", "Bad token.");
            }
        };
        let member_id = member.member_id.clone();
        party::Party::remove(&mut g, &member_id);
        let mf = frames::members_frame(&g);
        (member_id, mf, p.code.clone())
    };

    // Notify room and drop the leaving member's socket.
    st.app.hub.send(&p_code, &member_id, &json!({"type": protocol::FRAME_BYE, "reason": "left"})).await;
    st.app.hub.broadcast(&p_code, &members_f, &member_id).await;

    json_response(StatusCode::OK, json!({"ok": true}))
}

// ---------------------------------------------------------------------------
// Invite landing

async fn handle_invite_landing(
    State(st): State<Arc<ServerState>>,
    Path(code): Path<String>,
    ConnectInfo(_addr): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let code = codes::normalise(&code);
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let origin = invite::request_origin(&headers, host, false);

    if code.len() != codes::CODE_LENGTH {
        return (
            StatusCode::BAD_REQUEST,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            invite::render(&invite::InvitePageData {
                code: html_escape(&code),
                deep_link: String::new(),
                intent_uri: String::new(),
                server_origin: origin,
                current_song_title: String::new(),
                current_song_artist: String::new(),
                member_count: 0,
                is_active: false,
            }),
        ).into_response();
    }

    let Some(p) = st.app.store.find(&code) else {
        return (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            invite::render(&invite::InvitePageData {
                code,
                deep_link: String::new(),
                intent_uri: String::new(),
                server_origin: origin,
                current_song_title: String::new(),
                current_song_artist: String::new(),
                member_count: 0,
                is_active: false,
            }),
        ).into_response();
    };

    let (deep_link, intent_uri) = invite::deep_links(&code, &origin);

    let (title, artist, member_count) = {
        let g = p.lock();
        let title = g.playback.track.as_ref().map(|t| t.title.clone()).unwrap_or_default();
        let artist = g.playback.track.as_ref().map(|t| t.artist.clone()).unwrap_or_default();
        (title, artist, g.members.len() as i64)
    };

    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        invite::render(&invite::InvitePageData {
            code,
            deep_link,
            intent_uri,
            server_origin: origin,
            current_song_title: title,
            current_song_artist: artist,
            member_count,
            is_active: true,
        }),
    ).into_response()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

// ---------------------------------------------------------------------------
// WebSocket

async fn handle_websocket(
    State(st): State<Arc<ServerState>>,
    Path(code): Path<String>,
    ConnectInfo(_addr): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let token = socket_token(&headers);
    if token.is_empty() {
        return (StatusCode::UNAUTHORIZED, "missing token").into_response();
    }
    let p = match st.app.store.get(&code) {
        Ok(p) => p,
        Err(_) => return (StatusCode::NOT_FOUND, "no such party").into_response(),
    };
    let member = {
        let g = p.lock();
        match party::Party::authenticate(&g, &token) {
            Ok(m) => m,
            Err(_) => return (StatusCode::UNAUTHORIZED, "bad token").into_response(),
        }
    };

    // Answered only to a browser that offered it with its token; a native
    // client offers no subprotocol and gets none.
    let offered = headers
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>();
    let answer_protocol = offered.iter().any(|p| *p == SOCKET_PROTOCOL);

    ws.protocols(if answer_protocol { vec![SOCKET_PROTOCOL.to_string()] } else { vec![] })
        .on_upgrade(move |socket| async move {
            read_loop(st, p, member, socket).await;
        })
}

async fn read_loop(st: Arc<ServerState>, p: Arc<party::Party>, member: party::Member, socket: WebSocket) {
    // Read limit + idle deadline, as the Go handler sets them.
    let (writer, mut socket_rx) = hub::SafeConn::split(socket);
    {
        let mut g = p.lock();
        party::Party::mark_connected(&mut g, &member.member_id, true);
    }
    let sc = st.app.hub.attach(&p.code, &member.member_id, writer).await;

    // Welcome frame + membership broadcast.
    let (welcome, members_f) = {
        let g = p.lock();
        (
            json!({
                "type": protocol::FRAME_WELCOME,
                "you": member.to_wire(),
                "party": party::Party::to_wire(&g, &p.code),
                "serverMs": clock::now_ms(),
            }),
            frames::members_frame(&g),
        )
    };
    let _ = sc.write_json(&welcome).await;
    st.app.hub.broadcast(&p.code, &members_f, "").await;

    // Read loop.
    let mut idle = tokio::time::Instant::now() + Duration::from_millis(config::connection_idle_ms() as u64);
    loop {
        let msg = tokio::select! {
            m = socket_rx.next() => match m {
                Some(Ok(msg)) => msg,
                Some(Err(_)) | None => break,
            },
            _ = tokio::time::sleep_until(idle) => break,
        };
        let raw: axum::body::Bytes = match msg {
            Message::Text(t) => axum::body::Bytes::from(t.as_bytes().to_vec()),
            Message::Binary(b) => b.into(),
            Message::Ping(_) | Message::Pong(_) => continue,
            Message::Close(_) => break,
        };
        let Ok(frame) = serde_json::from_slice::<serde_json::Value>(&raw) else { continue };
        idle = tokio::time::Instant::now() + Duration::from_millis(config::connection_idle_ms() as u64);
        handle_socket_frame(&st, &p, &member, &sc, frame).await;
    }

    // Teardown, as the Go defer block.
    st.app.hub.detach(&p.code, &member.member_id, &sc).await;
    sc.close().await;
    let mf = {
        let mut g = p.lock();
        party::Party::mark_connected(&mut g, &member.member_id, false);
        frames::members_frame(&g)
    };
    st.app.hub.broadcast(&p.code, &mf, "").await;
}

async fn handle_socket_frame(
    st: &Arc<ServerState>,
    p: &Arc<party::Party>,
    member: &party::Member,
    sc: &Arc<hub::SafeConn>,
    frame: serde_json::Value,
) {
    let Some(kind) = frame.get("type").and_then(|t| t.as_str()).map(str::to_string) else { return };
    if kind.is_empty() {
        return;
    }

    // SpendFrameBudget on the member, and refresh LastSeen.
    let (allowed, mut m) = {
        let mut g = p.lock();
        let mut m = g.members.get(&member.member_id).cloned().unwrap_or_else(|| member.clone());
        let allowed = party::Party::spend_frame_budget(&mut m);
        if allowed {
            m.last_seen_ms = clock::now_ms();
            if let Some(slot) = g.members.get_mut(&member.member_id) {
                *slot = m.clone();
            }
        }
        (allowed, m)
    };
    if !allowed {
        let _ = sc.write_json(&json!({
            "type": protocol::FRAME_ERROR, "error": "rate_limited", "message": "Too many messages at once.",
        })).await;
        return;
    }

    match kind.as_str() {
        protocol::FRAME_PING => {
            let pong = json!({
                "type": protocol::FRAME_PONG,
                "clientMs": frame.get("clientMs").cloned().unwrap_or(serde_json::Value::Null),
                "serverMs": clock::now_ms(),
            });
            let _ = sc.write_json(&pong).await;
        }
        protocol::FRAME_SYNC => {
            let sf = { let g = p.lock(); frames::state_frame(&g) };
            let _ = sc.write_json(&sf).await;
        }
        protocol::FRAME_SYNC_QUEUE => {
            let qf = { let g = p.lock(); frames::queue_frame(&g) };
            let _ = sc.write_json(&qf).await;
        }
        protocol::FRAME_REPORT => {
            // Playhead position report from client for monitoring.
            if let Some(pos) = frame.get("positionMs").and_then(|v| v.as_f64()) {
                let g = p.lock();
                if g.playback.is_playing {
                    let drift = pos as i64 - g.playback.position_at(clock::now_ms());
                    if drift > 1500 || drift < -1500 {
                        println!("party {}: {} drifted {}ms", p.code, member.display_name, drift);
                    }
                }
            }
        }
        protocol::FRAME_CONTROL => {
            if !party::Party::spend_control_budget(&mut m) {
                let _ = sc.write_json(&json!({
                    "type": protocol::FRAME_ERROR, "error": "rate_limited", "message": "Too many controls at once.",
                })).await;
                return;
            }
            let action = frame.get("action").and_then(|a| a.as_str()).unwrap_or("").to_string();
            let queue_before = { let g = p.lock(); g.playback.queue_seq };
            let host_only = { let g = p.lock(); g.host_only_control };

            let ok = apply_control(p, st, member, &action, &frame, host_only).await;
            if ok {
                let queue_changed = {
                    let g = p.lock();
                    g.playback.queue_seq != queue_before
                };
                if queue_changed {
                    let qf = { let g = p.lock(); frames::queue_frame(&g) };
                    st.app.hub.broadcast(&p.code, &qf, "").await;
                }
                let sf = { let g = p.lock(); frames::state_frame(&g) };
                st.app.hub.broadcast(&p.code, &sf, "").await;
                if action == protocol::ACTION_KICK
                    || action == protocol::ACTION_SET_MAX_MEMBERS
                    || action == protocol::ACTION_SET_HOST_ONLY_CONTROL
                {
                    let mf = { let g = p.lock(); frames::members_frame(&g) };
                    st.app.hub.broadcast(&p.code, &mf, "").await;
                }
                let af = {
                    let g = p.lock();
                    match g.members.get(&member.member_id) {
                        Some(mm) => frames::activity_frame(mm, &action, &frame),
                        None => frames::activity_frame(member, &action, &frame),
                    }
                };
                st.app.hub.broadcast(&p.code, &af, "").await;
            }
        }
        _ => {}
    }
}

/// Port of applyControl. Returns success. Errors are written to the caller's
/// socket directly, exactly as the Go version does before broadcasting.
async fn apply_control(
    p: &Arc<party::Party>,
    st: &Arc<ServerState>,
    member: &party::Member,
    action: &str,
    frame: &serde_json::Value,
    host_only_control: bool,
) -> bool {
    // Enforced here rather than left to the clients: a stale build, a
    // backgrounded app still echoing an old intent, or something else entirely
    // must not be able to move the music for everybody.
    if protocol::is_control_action(action) && !(member.is_host || !host_only_control) {
        let _ = write_error(st, p, member, "host_only", "Only the host can control the music in this party.").await;
        return false;
    }

    let pos = frame.get("positionMs").and_then(|v| v.as_f64()).map(|v| v as i64);

    // Every arm computes a Result<((), Option<(code, message)>)> fully inside a
    // scope, so no guard is ever alive across the awaits below.
    let outcome: Result<(), (String, String)> = {
        let mut g = p.lock();
        let res = (|| {
            match action {
                protocol::ACTION_PLAY => {
                    g.playback.play(Some(&member.member_id), pos);
                    Ok(())
                }
                protocol::ACTION_PAUSE => {
                    g.playback.pause(Some(&member.member_id), pos);
                    Ok(())
                }
                protocol::ACTION_SEEK => {
                    let Some(pos) = pos else { return Err(("missing_position".into(), "seek requires positionMs".into())); };
                    g.playback.seek(Some(&member.member_id), pos);
                    Ok(())
                }
                protocol::ACTION_SET_TRACK => {
                    let Some(t) = party::track_from_wire(frame.get("track")) else {
                        return Err(("invalid_track".into(), "Track must include videoId".into()));
                    };
                    let is_playing = frame.get("isPlaying").and_then(|v| v.as_bool()).unwrap_or(true);
                    let q_index = frame.get("queueIndex").and_then(|v| v.as_i64()).map(|v| v as isize);
                    g.playback.set_track(Some(&member.member_id), Some(t), pos.unwrap_or(0), is_playing, q_index, Some(&member.display_name));
                    Ok(())
                }
                protocol::ACTION_SET_QUEUE => {
                    let tracks: Vec<party::Track> = frame
                        .get("queue")
                        .and_then(|q| q.as_array())
                        .map(|arr| arr.iter().filter_map(|v| party::track_from_wire(Some(v))).collect())
                        .unwrap_or_default();
                    let q_idx = frame.get("queueIndex").and_then(|v| v.as_i64()).unwrap_or(-1) as isize;
                    g.playback.set_queue(Some(&member.member_id), tracks, q_idx);
                    Ok(())
                }
                protocol::ACTION_QUEUE_ADD => {
                    let mut tracks: Vec<party::Track> = Vec::new();
                    if let Some(single) = frame.get("track") {
                        if let Some(t) = party::track_from_wire(Some(single)) {
                            tracks.push(t);
                        }
                    } else if let Some(arr) = frame.get("tracks").and_then(|t| t.as_array()) {
                        for item in arr {
                            if let Some(t) = party::track_from_wire(Some(item)) {
                                tracks.push(t);
                            }
                        }
                    }
                    let play_next = frame.get("playNext").and_then(|v| v.as_bool()).unwrap_or(false);
                    let (ok, reason) = g.playback.add_upcoming(Some(&member.member_id), &tracks, play_next);
                    if !ok {
                        if reason == "queue_full" {
                            return Err(("queue_full".into(), format!("Queue is full (maximum {} upcoming songs).", config::max_upcoming_queue())));
                        }
                        return Err((reason, "Could not add track to queue.".into()));
                    }
                    Ok(())
                }
                protocol::ACTION_QUEUE_REMOVE => {
                    let mut vid = frame.get("videoId").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if vid.is_empty() {
                        if let Some(idx) = frame.get("index").and_then(|v| v.as_i64()) {
                            if idx >= 0 && (idx as usize) < g.playback.queue.len() {
                                vid = g.playback.queue[idx as usize].video_id.clone();
                            }
                        }
                    }
                    if vid.is_empty() {
                        return Err(("missing_track".into(), "queueRemove requires videoId or index".into()));
                    }
                    if !g.playback.remove_upcoming(Some(&member.member_id), &vid) {
                        return Err(("not_found".into(), "Track is not in the upcoming queue".into()));
                    }
                    Ok(())
                }
                protocol::ACTION_QUEUE_CLEAR => {
                    if !g.playback.clear_upcoming(Some(&member.member_id)) {
                        return Err(("no_upcoming".into(), "No upcoming tracks to clear".into()));
                    }
                    Ok(())
                }
                protocol::ACTION_QUEUE_MOVE => {
                    let (Some(from), Some(to)) = (
                        frame.get("fromIndex").and_then(|v| v.as_i64()),
                        frame.get("toIndex").and_then(|v| v.as_i64()),
                    ) else {
                        return Err(("missing_indices".into(), "queueMove requires fromIndex and toIndex".into()));
                    };
                    let vid = frame.get("videoId").and_then(|v| v.as_str()).unwrap_or("");
                    if !g.playback.move_upcoming(Some(&member.member_id), from as isize, to as isize, vid) {
                        return Err(("invalid_move".into(), "Invalid queue move indices".into()));
                    }
                    Ok(())
                }
                protocol::ACTION_NEXT => {
                    if !g.playback.step(Some(&member.member_id), 1, Some(&member.display_name)) {
                        return Err(("end_of_queue".into(), "Already at the end of the queue.".into()));
                    }
                    Ok(())
                }
                protocol::ACTION_PREVIOUS => {
                    if !g.playback.step(Some(&member.member_id), -1, Some(&member.display_name)) {
                        return Err(("start_of_queue".into(), "Already at the beginning of the queue.".into()));
                    }
                    Ok(())
                }
                protocol::ACTION_SET_MAX_MEMBERS => {
                    let Some(value) = frame.get("maxMembers").and_then(|v| v.as_f64()) else {
                        return Err(("invalid_capacity".into(), "Choose a party size between 2 and 10.".into()));
                    };
                    if let Err(e) = party::Party::set_max_members(&mut g, member.is_host, value as i64) {
                        return Err((e.code, e.message));
                    }
                    Ok(())
                }
                protocol::ACTION_SET_AUTOPLAY => {
                    let Some(enabled) = frame.get("enabled").and_then(|v| v.as_bool()) else {
                        return Err(("invalid_autoplay".into(), "AutoPlay must be enabled or disabled.".into()));
                    };
                    g.playback.set_autoplay(Some(&member.member_id), enabled);
                    Ok(())
                }
                protocol::ACTION_SET_HOST_ONLY_CONTROL => {
                    let Some(enabled) = frame.get("enabled").and_then(|v| v.as_bool()) else {
                        return Err(("invalid_control_policy".into(), "Host-only control must be enabled or disabled.".into()));
                    };
                    if let Err(e) = party::Party::set_host_only_control(&mut g, member.is_host, enabled) {
                        return Err((e.code, e.message));
                    }
                    Ok(())
                }
                protocol::ACTION_KICK => {
                    let target = frame.get("memberId").and_then(|v| v.as_str()).unwrap_or("");
                    if !member.is_host {
                        return Err(("host_only".into(), "Only the host can remove listeners.".into()));
                    }
                    if target.is_empty() || target == member.member_id {
                        return Err(("invalid_member".into(), "Choose another listener to remove.".into()));
                    }
                    match party::Party::remove(&mut g, target) {
                        None => Err(("not_found".into(), "That listener is no longer in this party.".into())),
                        Some(_) => Ok(()),
                    }
                }
                _ => Err(("unknown_action".into(), format!("Unknown control action '{action}'"))),
            }
        })();
        res
    }; // guard dropped here, before any await

    match outcome {
        Ok(()) => {
            if action == protocol::ACTION_KICK {
                // Kicked member: notify, then close the socket.
                let target = frame.get("memberId").and_then(|v| v.as_str()).unwrap_or("").to_string();
                st.app.hub.send(&p.code, &target, &json!({
                    "type": protocol::FRAME_BYE, "reason": "kicked", "message": "The host removed you from this party.",
                })).await;
                st.app.hub.close_member(&p.code, &target).await;
            }
            true
        }
        Err((code, message)) => {
            let _ = write_error(st, p, member, &code, &message).await;
            false
        }
    }
}

/// Writes a control error frame to the sender only (Go: sc.WriteJSON to the
/// sender, not a broadcast).
async fn write_error(
    st: &Arc<ServerState>,
    p: &Arc<party::Party>,
    member: &party::Member,
    code: &str,
    msg: &str,
) -> Result<(), ()> {
    let target = st.app.hub.lookup(&p.code, &member.member_id).await;
    let payload = json!({
        "type": protocol::FRAME_ERROR, "error": code, "message": msg,
    });
    if let Some(t) = target {
        t.write_json(&payload).await;
    }
    Ok(())
}

fn party_error_response(e: party::PartyError) -> Response {
    json_error(
        StatusCode::from_u16(e.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        &e.code,
        &e.message,
    )
}

// ---------------------------------------------------------------------------
// main + router

fn build_router(st: Arc<ServerState>) -> axum::Router {
    axum::Router::new()
        .route("/", get(handle_root))
        .route("/healthz", get(handle_healthz))
        .route("/api/time", get(handle_time))
        .route("/api/parties", post(handle_create_party))
        .route("/api/parties/{code}/join", post(handle_join_party))
        .route("/api/parties/{code}", get(handle_get_party))
        .route("/api/parties/{code}/preview", get(handle_preview_party))
        .route("/api/parties/{code}/leave", post(handle_leave_party))
        .route("/api/presence", post(handle_presence))
        .route("/api/stats/live", get(handle_live_stats))
        .route("/api/stats/live/badge.svg", get(handle_live_badge))
        .route("/invite/{code}", get(handle_invite_landing))
        .route("/ws/parties/{code}", get(handle_websocket))
        .layer(axum::middleware::from_fn(cors_middleware))
        .with_state(st)
}

/// Port of corsMiddleware as axum middleware.
async fn cors_middleware(
    req: axum::http::Request<axum::body::Body>,
    next: axum::middleware::Next,
) -> Response {
    use axum::http::request::Parts;
    let (mut parts, body) = req.into_parts();
    let origin = parts
        .headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let is_options = parts.method == axum::http::Method::OPTIONS;
    let mut headers = parts.headers.clone();
    apply_cors(&mut headers, origin.as_deref());
    parts.headers = headers;
    let req = axum::http::Request::from_parts(parts, body);

    if is_options {
        let o = origin.as_deref().unwrap_or("");
        if !o.is_empty() && !config::is_allowed_origin(o) {
            return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
        }
        return (StatusCode::NO_CONTENT, "Origin".to_string()).into_response();
    }
    next.run(req).await
}

#[tokio::main]
async fn main() {
    let st = Arc::new(ServerState::new());

    // Background tickers, as main() launches them.
    let app_heartbeat = st.app.clone();
    tokio::spawn(async move {
        app_heartbeat.run_heartbeat().await;
    });
    let presence = st.presence.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(15));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await;
        loop {
            ticker.tick().await;
            presence.sweep(clock::now_ms());
        }
    });

    let addr = format!("0.0.0.0:{}", config::port());
    println!("BitChord Listen Together (Rust) starting on {addr}...");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("Server stopped: {e}"));
    axum::serve(
        listener,
        build_router(st.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
    .unwrap_or_else(|e| panic!("Server stopped: {e}"));
}
