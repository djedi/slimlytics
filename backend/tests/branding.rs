//! White-label client reporting (#161): asset validation, client-safe templates, branded email
//! rendering, and proof that branding and data never cross client boundaries. Every credential is
//! generated at runtime; fixtures are synthetic.
use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    Router,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::{Duration, Utc};
use serde_json::{json, Value};
use slimlytics_backend::{
    app,
    app::{deliver_briefings, enqueue_briefings},
    branding::{
        clean_brand_text, compose_client, data_url, metrics_allowed, sanitize_logo, template,
        EmailBrand, MAX_LOGO_BYTES, TEMPLATES,
    },
    briefings::{
        render_message, Briefing, Cadence, InlineImage, Mailer, NoSummarizer, OutgoingEmail,
        Record, SeoItem, SiteDigest, SmtpConfig,
    },
    shares::METRICS,
    AppState,
};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::sync::Mutex;
use tower::ServiceExt;
use uuid::Uuid;

// --- Asset fixtures, built byte by byte.

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |c, _| {
            (c >> 1) ^ (0xEDB8_8320 & 0_u32.wrapping_sub(c & 1))
        })
    })
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    let body = [kind.as_slice(), data].concat();
    out.extend(&body);
    out.extend(crc32(&body).to_be_bytes());
    out
}

fn png(width: u32, height: u32, extra: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::new_rgba8(width.max(1), height.max(1))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    if width == 0 || height == 0 {
        let mut header = out[16..29].to_vec();
        header[..4].copy_from_slice(&width.to_be_bytes());
        header[4..8].copy_from_slice(&height.to_be_bytes());
        out.splice(8..33, chunk(b"IHDR", &header));
    }
    out.splice(33..33, extra.concat());
    out
}

fn segment(marker: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, marker];
    out.extend((data.len() as u16 + 2).to_be_bytes());
    out.extend(data);
    out
}

fn jpeg(width: u16, height: u16, extra: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::new_rgb8(width.into(), height.into())
        .write_to(
            &mut std::io::Cursor::new(&mut out),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    out.splice(2..2, extra.concat());
    out
}

fn jpeg_without_tables(width: u16, height: u16, extra: &[Vec<u8>]) -> Vec<u8> {
    let mut frame = vec![8];
    frame.extend(height.to_be_bytes());
    frame.extend(width.to_be_bytes());
    frame.extend([1, 1, 0x11, 0]);
    let mut out = vec![0xFF, 0xD8];
    out.extend(extra.concat());
    out.extend(segment(0xC0, &frame));
    out.extend(segment(0xDA, &[1, 1, 0, 0, 63, 0]));
    // Entropy-coded data with a stuffed 0xFF and a restart marker.
    out.extend([1, 2, 0xFF, 0x00, 3, 0xFF, 0xD0, 4]);
    out.extend([0xFF, 0xD9]);
    out
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[test]
fn logos_are_reencoded_without_metadata_or_trailing_data() {
    let secret = random_secret();
    let text = chunk(b"tEXt", format!("Comment\0{secret}").as_bytes());
    let exif = chunk(b"eXIf", secret.as_bytes());
    let mut upload = png(64, 32, &[text, exif]);
    upload.extend(format!("<script>{secret}</script>").as_bytes());
    let logo = sanitize_logo(&upload).unwrap();
    assert_eq!(
        (logo.content_type, logo.width, logo.height),
        ("image/png", 64, 32)
    );
    assert!(!contains(&logo.body, &secret), "metadata must be removed");
    assert_eq!(sanitize_logo(&logo.body).unwrap().body, logo.body);

    let mut upload = jpeg(
        80,
        40,
        &[
            segment(0xE1, format!("Exif\0\0{secret}").as_bytes()),
            segment(0xFE, secret.as_bytes()),
        ],
    );
    upload.extend(secret.as_bytes());
    let logo = sanitize_logo(&upload).unwrap();
    assert_eq!(
        (logo.content_type, logo.width, logo.height),
        ("image/jpeg", 80, 40)
    );
    assert!(!contains(&logo.body, &secret));
    assert!(logo.body.ends_with(&[0xFF, 0xD9]));
    assert_eq!(sanitize_logo(&logo.body).unwrap().body, logo.body);
    assert!(data_url(logo.content_type, &logo.body).starts_with("data:image/jpeg;base64,"));
}

#[test]
fn unsafe_or_broken_logos_are_rejected() {
    let mut damaged = png(64, 64, &[])[..33].to_vec();
    damaged.extend(chunk(b"IDAT", b"not compressed pixels"));
    damaged.extend(chunk(b"IEND", b""));
    assert!(sanitize_logo(&damaged).is_err());
    let good = png(64, 64, &[]);
    let mut bad_crc = good.clone();
    bad_crc[20] ^= 1;
    let mut no_data = b"\x89PNG\r\n\x1a\n".to_vec();
    no_data.extend(chunk(b"IEND", b""));
    let big = chunk(b"tEXt", &vec![0; MAX_LOGO_BYTES]);
    for (name, bytes) in [
        ("empty", vec![]),
        (
            "svg",
            b"<svg xmlns='http://www.w3.org/2000/svg'><script>1</script></svg>".to_vec(),
        ),
        ("html", b"<!doctype html><script>1</script>".to_vec()),
        ("gif", b"GIF89a\x40\0\x40\0;".to_vec()),
        ("bad checksum", bad_crc),
        ("truncated png", good[..good.len() - 6].to_vec()),
        ("no pixels", no_data),
        ("too wide", png(4096, 64, &[])),
        ("too small", png(4, 4, &[])),
        ("zero", png(0, 0, &[])),
        (
            "unknown critical chunk",
            png(64, 64, &[chunk(b"EVIL", b"x")]),
        ),
        ("too large", png(64, 64, &[big])),
        ("truncated jpeg", jpeg(64, 64, &[])[..20].to_vec()),
        ("huge jpeg", jpeg(9000, 64, &[])),
        ("missing tables", jpeg_without_tables(64, 64, &[])),
        ("jpeg magic only", vec![0xFF, 0xD8, 0xFF, 0xD9]),
    ] {
        assert!(sanitize_logo(&bytes).is_err(), "{name} must be rejected");
    }
}

#[test]
fn templates_only_contain_shareable_metrics_and_gate_links() {
    for t in TEMPLATES {
        assert!(!t.metrics.is_empty());
        for metric in t.metrics {
            assert!(METRICS.contains(metric), "{metric} is not shareable");
        }
    }
    assert!(template("internal").is_none());
    let overview = template("overview").unwrap();
    let names = |v: &[&str]| v.iter().map(|m| (*m).to_owned()).collect::<Vec<_>>();
    assert!(metrics_allowed(overview, &names(&["visitors", "trend"])).is_ok());
    let error = metrics_allowed(overview, &names(&["visitors", "pages"])).unwrap_err();
    assert!(error.contains("pages"), "{error}");
}

#[test]
fn brand_text_is_single_line_and_bounded() {
    assert_eq!(clean_brand_text(" Acme  ", 60, "name").unwrap(), "Acme");
    for bad in ["a\r\nBcc: x", "a\u{202e}b", "a\0b"] {
        assert!(clean_brand_text(bad, 60, "name").is_err(), "{bad:?}");
    }
    assert!(clean_brand_text(&"x".repeat(61), 60, "name").is_err());
}

fn sample() -> Briefing {
    Briefing {
        cadence: Cadence::Weekly,
        timezone: "UTC".into(),
        from: "2026-12-14".parse().unwrap(),
        to: "2026-12-20".parse().unwrap(),
        sites: vec![SiteDigest {
            name: "<b>Shop</b>".into(),
            page_views: 1200,
            previous_page_views: 1000,
            visitors: 400,
            previous_visitors: 200,
            record: Some(Record {
                date: "2026-12-18".parse().unwrap(),
                page_views: 300,
                previous_best: 250,
            }),
            tracking_issue: Some("No events for 3 days".into()),
            seo: vec![SeoItem {
                subject: "/internal-draft".into(),
                action: "Rewrite the title".into(),
                potential_clicks: 42.0,
            }],
            ai_visitors: 12,
            previous_ai_visitors: 4,
            ..Default::default()
        }],
        omitted_sites: 2,
    }
}

fn brand(template_key: &str, attribution: bool) -> EmailBrand {
    EmailBrand {
        name: "Acme & Co".into(),
        accent: Some("#aa3300".into()),
        footer: "Questions? <reply>".into(),
        attribution,
        template: template(template_key).unwrap(),
        logo: true,
    }
}

#[test]
fn client_emails_hide_internal_sections_and_the_product_name() {
    let mail = compose_client(
        &sample(),
        &brand("overview", false),
        "https://u.example.test/x",
    );
    assert_eq!(
        mail.subject,
        "Acme & Co weekly report: 1,200 page views (+20%) across 1 site"
    );
    for body in [&mail.text, &mail.html] {
        for internal in [
            "Slimlytics",
            "No events for 3 days",
            "/internal-draft",
            "Rewrite the title",
            "TOP ACTION",
            "AI assistants",
            "best day",
            "/app",
        ] {
            assert!(!body.contains(internal), "{internal} leaked: {body}");
        }
        assert!(body.contains("1,200"));
        assert!(body.contains("https://u.example.test/x"));
    }
    assert!(mail.html.contains("&lt;b&gt;Shop&lt;/b&gt;"));
    assert!(!mail.html.contains("<b>Shop"));
    assert!(mail.html.contains("Questions? &lt;reply&gt;"));
    assert!(mail.html.contains("cid:brand-logo"));
    assert!(mail.html.contains("#aa3300"));

    let full = compose_client(&sample(), &brand("full", true), "https://u.example.test/x");
    for body in [&full.text, &full.html] {
        assert!(body.contains("best day") && body.contains("AI assistants"));
        assert!(body.contains("Slimlytics"), "attribution on");
        assert!(!body.contains("No events for 3 days"));
    }
}

#[test]
fn branded_messages_are_multipart_with_an_inline_logo() {
    let logo = sanitize_logo(&png(64, 64, &[])).unwrap();
    let mut email = OutgoingEmail {
        to: format!("{}@example.test", Uuid::new_v4().simple()),
        subject: "Report".into(),
        text: "plain".into(),
        message_id: "id@reports".into(),
        from_name: Some("Åcme\r\nBcc: x@example.test".into()),
        html: Some("<p>rich</p>".into()),
        logo: Some(InlineImage {
            content_type: logo.content_type.into(),
            body: logo.body.clone(),
        }),
        ..Default::default()
    };
    let raw = render_message("reports@example.test", &email, Utc::now());
    assert!(raw.contains("From: =?utf-8?B?"), "{raw}");
    assert!(raw.contains("<reports@example.test>\r\n"));
    assert!(!raw.contains("\r\nBcc:"), "{raw}");
    assert!(!raw.contains("Slimlytics"));
    for needle in [
        "multipart/alternative",
        "multipart/related",
        "Content-ID: <brand-logo>",
        "Content-Type: image/png",
        "text/html; charset=utf-8",
        &STANDARD.encode("plain"),
        &STANDARD.encode("<p>rich</p>"),
    ] {
        assert!(raw.contains(needle), "missing {needle} in {raw}");
    }
    assert!(raw.lines().all(|line| line.len() <= 998));
    // Plain reports keep their original single-part form and sender.
    email.html = None;
    email.logo = None;
    email.from_name = None;
    let plain = render_message("reports@example.test", &email, Utc::now());
    assert!(plain.contains("From: Slimlytics <reports@example.test>"));
    assert!(!plain.contains("multipart"));
}

// --- Database-backed isolation tests.

#[derive(Default)]
struct FakeMailer(Mutex<Vec<OutgoingEmail>>);

impl Mailer for FakeMailer {
    async fn send(&self, email: &OutgoingEmail) -> Result<(), String> {
        self.0.lock().unwrap().push(email.clone());
        Ok(())
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn branding_and_data_never_cross_client_boundaries() {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    let state = AppState::new(pool.clone(), random_secret(), random_secret().into_bytes())
        .with_public_url("https://reports.example.test")
        .unwrap()
        .with_briefing_features(
            Some(SmtpConfig::parse("smtp://127.0.0.1:1", "reports@example.test").unwrap()),
            true,
        );
    let router = app(state.clone()).layer(axum::extract::connect_info::MockConnectInfo(
        "192.0.2.7:8000".parse::<std::net::SocketAddr>().unwrap(),
    ));
    let (agency, agency_id, agency_email) = register(&router).await;
    let (rival, rival_id, _) = register(&router).await;
    let (site_a, name_a) = create_site(&router, &agency).await;
    let (site_b, name_b) = create_site(&router, &agency).await;
    let client_a = create_group(&router, &agency, &[&site_a]).await;
    let client_b = create_group(&router, &agency, &[&site_b]).await;
    let brand_a = format!("Brand A {}", Uuid::new_v4().simple());
    let brand_b = format!("Brand B {}", Uuid::new_v4().simple());

    // --- Configuration is private to the portfolio's owner, and validated.
    let path_a = format!("/api/portfolios/{client_a}/brand");
    let path_b = format!("/api/portfolios/{client_b}/brand");
    let input = |name: &str, template: &str| {
        json!({"displayName": name, "accentColor": "#AA3300", "footer": "Prepared for you",
               "attribution": false, "template": template})
    };
    for (method, body) in [
        ("GET", None),
        ("PUT", Some(input("Mine", "full"))),
        ("DELETE", None),
    ] {
        let (status, _) = call(&router, method, &path_a, Some(&rival), body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method}");
    }
    let (status, _) = call(&router, "GET", &path_a, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for bad in [
        json!({"displayName": ""}),
        json!({"displayName": "a\nb"}),
        json!({"displayName": "A", "accentColor": "red;}"}),
        json!({"displayName": "A", "template": "internal"}),
        json!({}),
    ] {
        let (status, body) = call(&router, "PUT", &path_a, Some(&agency), Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    let logo_a = format!("{path_a}/logo");
    assert_eq!(
        upload(&router, &logo_a, &agency, png(64, 64, &[])).await.0,
        StatusCode::BAD_REQUEST,
        "a logo needs branding first"
    );
    for (path, name) in [(&path_a, &brand_a), (&path_b, &brand_b)] {
        let (status, body) = call(
            &router,
            "PUT",
            path,
            Some(&agency),
            Some(input(name, "acquisition")),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["accentColor"], "#aa3300");
    }
    assert_eq!(
        upload(&router, &logo_a, &rival, png(64, 64, &[])).await.0,
        StatusCode::NOT_FOUND
    );
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec();
    assert_eq!(
        upload(&router, &logo_a, &agency, svg).await.0,
        StatusCode::BAD_REQUEST
    );
    let (status, saved) = upload(&router, &logo_a, &agency, png(64, 64, &[])).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let logo_url_a = saved["logo"].as_str().unwrap().to_owned();
    let logo_b = format!("{path_b}/logo");
    let (_, saved) = upload(&router, &logo_b, &agency, png(48, 48, &[])).await;
    let logo_url_b = saved["logo"].as_str().unwrap().to_owned();
    assert_ne!(logo_url_a, logo_url_b);
    let (_, rivals) = call(&router, "GET", "/api/portfolio", Some(&rival), None).await;
    assert!(!rivals.to_string().contains("Brand "));

    // --- Shared dashboards: only a portfolio that is yours and holds the site can brand a link.
    let shares_a = format!("/api/sites/{site_a}/shares");
    let share = |portfolio: &str, metrics: Value| json!({"kind": "client", "metrics": metrics, "rangeDays": 28, "portfolioId": portfolio});
    let (status, _) = call(
        &router,
        "POST",
        &shares_a,
        Some(&agency),
        Some(share(&client_b, json!(["visitors"]))),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another client's branding");
    // A co-admin of the site still cannot borrow the agency's branding.
    set_role(&pool, &site_a, rival_id, "admin").await;
    let (status, _) = call(
        &router,
        "POST",
        &shares_a,
        Some(&rival),
        Some(share(&client_a, json!(["visitors"]))),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another user's branding");
    let (status, body) = call(
        &router,
        "POST",
        &shares_a,
        Some(&agency),
        Some(share(&client_a, json!(["visitors", "pages"]))),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "outside template: {body}");
    let (status, _) = call(
        &router,
        "POST",
        &shares_a,
        Some(&agency),
        Some(json!({"kind":"badge","metrics":["visitors"],"rangeDays":28,"portfolioId":client_a})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "badges have no branding");
    let (status, link) = call(
        &router,
        "POST",
        &shares_a,
        Some(&agency),
        Some(share(&client_a, json!(["visitors", "referrers"]))),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{link}");
    assert_eq!(link["branding"], json!({"name": brand_a, "active": true}));
    let shared = format!("/api/shared/{}", link["token"].as_str().unwrap());
    let link_path = format!("{shares_a}/{}", link["id"].as_str().unwrap());
    let (_, view) = call(&router, "GET", &shared, None, None).await;
    assert_eq!(view["brand"]["name"], brand_a.as_str());
    assert_eq!(view["brand"]["logo"], logo_url_a.as_str());
    assert_eq!(view["attribution"], false);
    for private in [&brand_b, &logo_url_b, &name_b, &client_a, &agency_email] {
        assert!(!view.to_string().contains(private.as_str()), "{private}");
    }
    let (status, _) = call(
        &router,
        "PATCH",
        &link_path,
        Some(&agency),
        Some(json!({"metrics": ["visitors", "pages"]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "edits obey the template");

    // Model a stale link revision (including a warm cache) paired with a narrower brand.
    for (key, expected) in [
        ("overview", StatusCode::NOT_FOUND),
        ("acquisition", StatusCode::OK),
    ] {
        sqlx::query("UPDATE portfolio_brands SET template=$1 WHERE portfolio_id=$2::uuid")
            .bind(key)
            .bind(&client_a)
            .execute(&pool)
            .await
            .unwrap();
        let (status, body) = call(&router, "GET", &shared, None, None).await;
        assert_eq!(status, expected, "stale metrics must fail closed");
        if key == "overview" {
            assert!(body.get("data").is_none());
        }
    }
    let (status, _) = call(
        &router,
        "PATCH",
        &link_path,
        Some(&rival),
        Some(json!({"portfolioId":null,"metrics":["visitors","pages"]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "co-admin cannot detach and widen"
    );

    // A password-protected link reveals no client name before it is unlocked.
    let mut protected = share(&client_a, json!(["visitors"]));
    protected["password"] = json!(random_secret());
    let (_, locked) = call(&router, "POST", &shares_a, Some(&agency), Some(protected)).await;
    let path = format!("/api/shared/{}", locked["token"].as_str().unwrap());
    let (_, locked) = call(&router, "GET", &path, None, None).await;
    assert_eq!(
        locked,
        json!({"locked": true, "kind": "client", "attribution": false})
    );

    // Narrowing the template narrows published links at once, and widening never re-exposes.
    for name in ["overview", "full"] {
        let (status, body) = call(
            &router,
            "PUT",
            &path_a,
            Some(&agency),
            Some(input(&brand_a, name)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, view) = call(&router, "GET", &shared, None, None).await;
        assert_eq!(view["metrics"], json!(["visitors"]), "{name}");
        assert_eq!(view["data"]["reports"], json!({}));
    }

    // Moving the site to another client drops the branding immediately; no data widens.
    let group_a = format!("/api/portfolios/{client_a}");
    let (status, _) = call(
        &router,
        "PATCH",
        &group_a,
        Some(&agency),
        Some(json!({"siteIds": []})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, view) = call(&router, "GET", &shared, None, None).await;
    assert_eq!(view["brand"], Value::Null);
    assert!(!view.to_string().contains(&brand_a));
    assert_eq!(view["metrics"], json!(["visitors"]));
    let (_, list) = call(&router, "GET", &shares_a, Some(&agency), None).await;
    assert_eq!(list["shares"][0]["branding"]["active"], false);
    let restore = json!({"siteIds": [site_a]});
    call(&router, "PATCH", &group_a, Some(&agency), Some(restore)).await;
    // The brand owner losing management of the site also drops it.
    set_role(&pool, &site_a, agency_id, "viewer").await;
    let (_, view) = call(&router, "GET", &shared, None, None).await;
    assert_eq!(view["brand"], Value::Null);
    set_role(&pool, &site_a, agency_id, "owner").await;

    // --- Email: scoped to one portfolio, branded, and rechecked at delivery.
    let reports_a = format!("/api/portfolios/{client_a}/reports");
    let weekly_a = format!("{reports_a}/weekly");
    for (method, path, body) in [
        ("GET", reports_a.clone(), None),
        ("PUT", weekly_a.clone(), Some(json!({"sendHour": 9}))),
        ("GET", format!("{weekly_a}/preview"), None),
    ] {
        let (status, _) = call(&router, method, &path, Some(&rival), body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    let (status, preview) = call(
        &router,
        "GET",
        &format!("{weekly_a}/preview"),
        Some(&agency),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    for key in ["text", "html"] {
        let body = preview[key].as_str().unwrap();
        assert!(body.contains(&brand_a) && body.contains(&name_a));
        assert!(!body.contains(&brand_b) && !body.contains(&name_b));
        assert!(!body.contains("Slimlytics"));
    }
    assert!(preview["html"].as_str().unwrap().contains(&logo_url_a));
    sqlx::query(
        "INSERT INTO briefing_email_verifications(user_id,email,code_hash,expires_at,verified_at)
         VALUES($1,$2,repeat('0',64),now(),now())",
    )
    .bind(agency_id)
    .bind(&agency_email)
    .execute(&pool)
    .await
    .unwrap();
    let (status, _) = call(
        &router,
        "PUT",
        &weekly_a,
        Some(&agency),
        Some(json!({"aiSummary": true})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "client reports have no AI");
    let weekly_b = format!("/api/portfolios/{client_b}/reports/weekly");
    for path in [&weekly_a, &weekly_b] {
        let enable = json!({"enabled": true, "timezone": "Pacific/Auckland"});
        let (status, body) = call(&router, "PUT", path, Some(&agency), Some(enable)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    // The personal report stays separate and off.
    let (_, own) = call(
        &router,
        "GET",
        "/api/account/briefings",
        Some(&agency),
        None,
    )
    .await;
    assert_eq!(own["subscriptions"].as_array().unwrap().len(), 2);
    assert!(own["subscriptions"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["enabled"] == false));
    let weekly = "/api/portfolio/intelligence/weekly_briefing";
    let (_, own) = call(&router, "GET", weekly, Some(&agency), None).await;
    assert_eq!(own["period"]["timezone"], "UTC", "not a client's schedule");
    make_due(&pool, agency_id).await;
    let queued = enqueue_briefings(&state, &NoSummarizer, Utc::now())
        .await
        .unwrap();
    assert_eq!(queued, 2);
    // Client B's site leaves its portfolio after queueing: that email must never go out.
    call(
        &router,
        "PATCH",
        &format!("/api/portfolios/{client_b}"),
        Some(&agency),
        Some(json!({"siteIds": []})),
    )
    .await;
    let mailer = FakeMailer::default();
    let summary = deliver_briefings(&state, &mailer, Utc::now() + Duration::seconds(1))
        .await
        .unwrap();
    assert_eq!((summary.delivered, summary.cancelled), (1, 1));
    {
        let sent = mailer.0.lock().unwrap();
        let mail = &sent[0];
        assert_eq!(mail.to, agency_email);
        assert_eq!(mail.from_name.as_deref(), Some(brand_a.as_str()));
        assert!(mail.logo.is_some());
        let html = mail.html.as_deref().unwrap();
        assert!(html.contains(&brand_a) && html.contains(&name_a));
        assert!(!html.contains(&brand_b) && !html.contains(&name_b));
    }
    // A saved replacement brand must invalidate an already queued client email.
    let later = Utc::now() + Duration::days(8);
    make_due(&pool, agency_id).await;
    assert_eq!(
        enqueue_briefings(&state, &NoSummarizer, later)
            .await
            .unwrap(),
        1
    );
    let (status, _) = call(
        &router,
        "PUT",
        &path_a,
        Some(&agency),
        Some(json!({"displayName":"Replacement","template":"overview"})),
    )
    .await;
    assert!(status.is_success());
    let summary = deliver_briefings(&state, &mailer, later + Duration::seconds(1))
        .await
        .unwrap();
    assert_eq!((summary.delivered, summary.cancelled), (0, 1));
    let kept: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM briefing_deliveries WHERE user_id=$1
           AND (body<>'' OR body_html IS NOT NULL OR logo IS NOT NULL)",
    )
    .bind(agency_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kept, 0, "sent and cancelled content is cleared");

    // The database itself refuses a report that pairs one user with another's branding.
    let crossed = sqlx::query(
        "INSERT INTO briefing_subscriptions(user_id,cadence,portfolio_id) VALUES($1,'daily',$2::uuid)",
    )
    .bind(rival_id)
    .bind(&client_a)
    .execute(&pool)
    .await;
    assert!(crossed.is_err());

    // --- Removing branding turns its reports off and unbrands its links.
    let (status, _) = call(&router, "DELETE", &path_a, Some(&agency), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, view) = call(&router, "GET", &shared, None, None).await;
    assert_eq!(view["brand"], Value::Null);
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM briefing_subscriptions WHERE portfolio_id=$1::uuid",
    )
    .bind(&client_a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    sqlx::query("DELETE FROM users WHERE id=ANY($1)")
        .bind(vec![agency_id, rival_id])
        .execute(&pool)
        .await
        .unwrap();
}

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

async fn make_due(pool: &PgPool, user: Uuid) {
    sqlx::query(
        "UPDATE briefing_subscriptions SET next_run_at=now()-interval '1 minute'
         WHERE user_id=$1 AND enabled",
    )
    .bind(user)
    .execute(pool)
    .await
    .unwrap();
}

async fn set_role(pool: &PgPool, site: &str, user: Uuid, role: &str) {
    sqlx::query(
        "INSERT INTO site_memberships(site_id,user_id,role) VALUES($1::uuid,$2,$3::membership_role)
         ON CONFLICT (site_id,user_id) DO UPDATE SET role=EXCLUDED.role",
    )
    .bind(site)
    .bind(user)
    .bind(role)
    .execute(pool)
    .await
    .unwrap();
}

async fn register(router: &Router) -> (String, Uuid, String) {
    let email = format!("{}@example.test", Uuid::new_v4().simple());
    let (status, body) = call(
        router,
        "POST",
        "/api/auth/register",
        None,
        Some(json!({"email": email, "password": random_secret()})),
    )
    .await;
    assert!(status.is_success(), "{status}: {body}");
    let token = body["token"].as_str().unwrap().to_owned();
    let (_, me) = call(router, "GET", "/api/auth/me", Some(&token), None).await;
    let id = me["id"].as_str().unwrap().parse().unwrap();
    (token, id, email)
}

async fn create_site(router: &Router, token: &str) -> (String, String) {
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let name = format!("Site {}", Uuid::new_v4().simple());
    let (status, body) = call(
        router,
        "POST",
        "/api/sites",
        Some(token),
        Some(json!({"name": name, "domain": domain, "timezone": "UTC",
                    "allowed_origins": [format!("https://{domain}")]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    (body["id"].as_str().unwrap().to_owned(), name)
}

async fn create_group(router: &Router, token: &str, sites: &[&str]) -> String {
    let (status, body) = call(
        router,
        "POST",
        "/api/portfolios",
        Some(token),
        Some(json!({"name": Uuid::new_v4().to_string(), "siteIds": sites})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["brand"], Value::Null);
    body["id"].as_str().unwrap().to_owned()
}

async fn upload(router: &Router, uri: &str, token: &str, bytes: Vec<u8>) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("PUT")
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(bytes))
        .unwrap();
    send(router, request).await
}

async fn call(
    router: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let body = body.map_or_else(Body::empty, |value| Body::from(value.to_string()));
    send(router, builder.body(body).unwrap()).await
}

async fn send(router: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
