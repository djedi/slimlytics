//! `slimlytics portfolio <tool>` calls the portfolio intelligence API with the same bounded
//! parameters as the MCP tools and prints its envelope unchanged.
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    thread,
};
use uuid::Uuid;

/// Random at runtime: no fixed test credentials or identifiers.
fn random_u128() -> u128 {
    use std::hash::{BuildHasher, Hasher};
    let mut value = 0_u128;
    for _ in 0..2 {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(value);
        value = (value << 64) | u128::from(hasher.finish());
    }
    value
}

fn random_token() -> String {
    format!("slyt_{:032x}", random_u128())
}

fn serve_once(status: &'static str, body: String) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0_u8; 8192];
        let length = stream.read(&mut request).unwrap();
        let request = String::from_utf8_lossy(&request[..length]).into_owned();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
        request
    });
    (format!("http://{address}"), handle)
}

#[test]
fn portfolio_tools_call_the_intelligence_api() {
    let token = random_token();
    let site = Uuid::from_u128(random_u128());
    let body = format!(
        r#"{{"tool":"traffic_changes","schemaVersion":1,"generatedAt":"2026-12-22T00:00:00Z","period":{{"days":14}},"coverage":{{"sitesInScope":1,"sitesChecked":1,"partial":[]}},"alerts":{{"firing":0,"unread":0,"items":[]}},"items":[{{"siteId":"{site}","siteName":"Shop","kind":"unusualTraffic","title":"Visitors fell 80%","links":{{"dashboard":"https://a.example/app/{site}/overview","api":"/api/sites/{site}/overview"}}}}],"totalItems":1,"truncated":false}}"#
    );
    let (url, server) = serve_once("200 OK", body);
    let output = Command::new(env!("CARGO_BIN_EXE_slimlytics"))
        .args([
            "--json",
            "--api-url",
            &url,
            "portfolio",
            "traffic-changes",
            "--days",
            "14",
            "--limit",
            "5",
            "--site",
            &site.to_string(),
        ])
        .env("SLIMLYTICS_TOKEN", &token)
        .output()
        .unwrap();
    let request = server.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        request.starts_with(&format!(
            "GET /api/portfolio/intelligence/traffic_changes?days=14&limit=5&siteIds={site} HTTP/1.1\r\n"
        )),
        "{request}"
    );
    assert!(request
        .to_ascii_lowercase()
        .contains(&format!("authorization: bearer {token}\r\n")));
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["tool"], "traffic_changes");
    assert_eq!(value["items"][0]["kind"], "unusualTraffic");

    // Human output names each item with its site and dashboard link.
    let (url, server) = serve_once("200 OK", String::from_utf8(output.stdout.clone()).unwrap());
    let human = Command::new(env!("CARGO_BIN_EXE_slimlytics"))
        .args(["--api-url", &url, "portfolio", "traffic-changes"])
        .env("SLIMLYTICS_TOKEN", &token)
        .output()
        .unwrap();
    let request = server.join().unwrap();
    assert!(request.starts_with("GET /api/portfolio/intelligence/traffic_changes HTTP/1.1\r\n"));
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(text.contains("Shop"), "{text}");
    assert!(text.contains("Visitors fell 80%"), "{text}");
    assert!(text.contains("/app/"), "{text}");
}

#[test]
fn rejects_oversized_site_filters() {
    use slimlytics_cli::{portfolio_path, PortfolioQuery};
    let query = PortfolioQuery {
        sites: vec![Uuid::nil(); 201],
        ..Default::default()
    };
    assert!(portfolio_path("portfolio_overview", &query).is_err());
}

#[test]
fn portfolio_errors_and_invalid_arguments_fail() {
    let token = random_token();
    let (url, server) = serve_once(
        "403 Forbidden",
        r#"{"error":{"code":"forbidden","message":"forbidden"}}"#.into(),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_slimlytics"))
        .args(["--json", "--api-url", &url, "portfolio", "weekly-briefing"])
        .env("SLIMLYTICS_TOKEN", &token)
        .output()
        .unwrap();
    server.join().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("forbidden"));

    // Bounds are checked locally before any request is made.
    for args in [["--limit", "0"], ["--limit", "51"], ["--days", "3"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_slimlytics"))
            .args(["--api-url", "http://127.0.0.1:9", "portfolio", "overview"])
            .args(args)
            .env("SLIMLYTICS_TOKEN", &token)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}");
    }
}
