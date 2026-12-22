//! Public tracker detector over HTTP. Needs no database (the pool is lazy and never used) and
//! never contacts a real website: every destination is refused or fails DNS (`.invalid`).
//! Secrets are generated at runtime.

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{header, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use slimlytics_backend::{app, AppState};
use sqlx::postgres::PgPoolOptions;
use std::net::SocketAddr;
use tower::ServiceExt;
use uuid::Uuid;

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn router() -> Router {
    let pool = PgPoolOptions::new()
        .connect_lazy(&format!(
            "postgres://unused:{}@localhost/unused",
            Uuid::new_v4().simple()
        ))
        .unwrap();
    app(AppState::new(
        pool,
        random_secret(),
        random_secret().into_bytes(),
    ))
}

async fn check(router: &Router, peer: u8, body: Value) -> (StatusCode, Value) {
    let mut request = Request::post("/api/tools/tracker-check")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([198, 51, 100, peer], 40000))));
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes))),
    )
}

#[tokio::test]
async fn refuses_private_local_and_malformed_destinations_without_auth() {
    let router = router();
    for url in [
        "http://127.0.0.1/",
        "http://169.254.169.254/latest/meta-data/",
        "http://10.0.0.8/",
        "localhost",
        "https://example.com:8443/",
        "https://user:pw@example.com/",
        "file:///etc/passwd",
    ] {
        let (status, body) = check(&router, 1, json!({ "url": url })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{url}: {body}");
    }
    let (status, _) = check(&router, 1, json!({ "url": "example.com", "extra": 1 })).await;
    assert!(status.is_client_error());
}

#[tokio::test]
async fn unreachable_site_returns_a_failed_page_finding_and_paste_cta() {
    let router = router();
    let host = format!("{}.invalid", Uuid::new_v4().simple());
    let (status, report) = check(
        &router,
        2,
        json!({ "url": format!("{host}/pricing?session=secret") }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["source"], "server");
    assert_eq!(report["requestedUrl"], format!("https://{host}/pricing"));
    assert!(!report.to_string().contains("secret"));
    assert_eq!(report["findings"][0]["id"], "page");
    assert_eq!(report["findings"][0]["severity"], "fail");
    assert_eq!(report["cta"]["href"], "#paste");
    assert!(report["limits"].as_array().unwrap().len() >= 3);
}

#[tokio::test]
async fn limits_checks_per_client_and_per_destination() {
    let router = router();
    let host = format!("{}.invalid", Uuid::new_v4().simple());
    // Five checks per client per minute.
    for _ in 0..5 {
        let (status, _) = check(&router, 3, json!({ "url": format!("a.{host}") })).await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, _) = check(&router, 3, json!({ "url": format!("b.{host}") })).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // Ten checks per destination host per minute, whatever the client.
    let target = format!("c.{host}");
    for peer in 10..20 {
        let (status, _) = check(&router, peer, json!({ "url": &target })).await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, _) = check(&router, 30, json!({ "url": &target })).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let alias = format!("www.{target}.");
    let (status, _) = check(&router, 31, json!({ "url": alias })).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}
