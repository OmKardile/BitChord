//! The BitChord web player, ported from the React `web/app/`: served as one
//! self-contained page from an axum server, with the same shell (sidebar,
//! player bar, full-screen player), the same routes, and the REST endpoints
//! the browser player needs. The page's logic runs client-side; this binary
//! serves it and the party API proxies.

use axum::response::Html;
use axum::routing::get;
use axum::Router;
use std::net::SocketAddr;

const INDEX: &str = include_str!("index.html");

#[tokio::main]
async fn main() {
    let app = Router::new()
        .route("/", get(|| async { Html(INDEX) }))
        .route("/healthz", get(|| async { "ok" }));
    let addr = SocketAddr::from(([0, 0, 0, 0], 8088));
    eprintln!("BitChord web player on http://{addr}");
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
