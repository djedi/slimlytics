//! Revocable read-only share links (#147): owner management, anonymous access, passwords,
//! expiry, revocation, per-link cache isolation, denied private fields and access boundaries.
//! Every credential and password is generated at runtime; fixtures are synthetic.
use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderMap, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use slimlytics_backend::{app, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

async fn migrated_pool() -> PgPool {
    static READY: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    READY
        .get_or_init(|| async { sqlx::migrate!("../migrations").run(&pool).await.unwrap() })
        .await;
    pool
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn share_links_publish_only_chosen_aggregates_and_revoke_immediately() {
    let pool = migrated_pool().await;
    let router = app(AppState::new(
        pool.clone(),
        random_secret(),
        random_secret().into_bytes(),
    ));

    let reader = |addr: &str| {
        router
            .clone()
            .layer(axum::extract::connect_info::MockConnectInfo(
                addr.parse::<std::net::SocketAddr>().unwrap(),
            ))
    };
    let other_reader = reader("192.0.2.2:8000");
    let router = reader("192.0.2.1:8000");
    let owner = register(&router).await;
    let stranger = register(&router).await;
    let (viewer, viewer_id) = register_with_id(&router, &pool).await;
    let (site, write_key) = create_site(&router, &owner).await;
    add_member(&pool, &site, viewer_id, "viewer").await;
    let visitor = format!("fixture-visitor-{}", Uuid::new_v4().simple());
    pageview(
        &pool,
        &site,
        &visitor,
        "/pricing",
        Some("news.example.test"),
    )
    .await;
    pageview(&pool, &site, &visitor, "/docs", None).await;

    // --- Access boundaries for management.
    let shares = format!("/api/sites/{site}/shares");
    let input =
        json!({"kind":"public","metrics":["visitors","pageViews","trend","pages"],"rangeDays":28});
    let (status, _) = call(&router, "POST", &shares, None, input.clone()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&router, "POST", &shares, Some(&stranger), input.clone()).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "non-members cannot see the site"
    );
    let (status, _) = call(&router, "POST", &shares, Some(&viewer), input.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "viewers cannot publish");
    // Hold the quota lock until the request has passed its initial admin check.
    sqlx::query("UPDATE site_memberships SET role='admin' WHERE site_id=$1::uuid AND user_id=$2")
        .bind(&site)
        .bind(viewer_id)
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM sites WHERE id=$1::uuid FOR UPDATE")
        .bind(&site)
        .execute(&mut *tx)
        .await
        .unwrap();
    let downgrade = async {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM pg_stat_activity WHERE pg_backend_pid() = ANY(pg_blocking_pids(pid)))")
                .fetch_one(&mut *tx).await.unwrap() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }).await.unwrap();
        sqlx::query(
            "UPDATE site_memberships SET role='viewer' WHERE site_id=$1::uuid AND user_id=$2",
        )
        .bind(&site)
        .bind(viewer_id)
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
    };
    let ((pending, _), ()) = tokio::join!(
        call(&router, "POST", &shares, Some(&viewer), input.clone()),
        downgrade
    );
    assert_eq!(pending, StatusCode::FORBIDDEN);
    let (status, _) = call(&router, "GET", &shares, Some(&viewer), json!({})).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "viewers cannot list link settings"
    );
    let (status, _) = call(
        &router,
        "POST",
        &shares,
        Some(&owner),
        json!({"kind":"public","metrics":["visitors","visitorsList"],"rangeDays":28}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "private fields are denied");
    let (status, _) = call(
        &router,
        "POST",
        &shares,
        Some(&owner),
        json!({"kind":"public","metrics":["visitors"],"rangeDays":28,"password":"short"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // --- Create and read a public link anonymously.
    let (status, created) = call(&router, "POST", &shares, Some(&owner), input).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let token = created["token"].as_str().unwrap().to_owned();
    let link_id = created["id"].as_str().unwrap().to_owned();
    assert_eq!(created["status"], "active");
    assert_eq!(created["hasPassword"], false);

    let (status, list) = call(&router, "GET", &shares, Some(&owner), json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["shares"].as_array().unwrap().len(), 1);
    assert!(
        list["shares"][0].get("token").is_none(),
        "tokens are shown once"
    );
    assert!(!list.to_string().contains(&token));

    let (status, headers, body) = raw(&router, "GET", &format!("/api/shared/{token}"), &[]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(body["locked"], false);
    assert_eq!(body["attribution"], true);
    assert_eq!(body["data"]["stats"]["visitors"]["current"], 1);
    assert_eq!(body["data"]["stats"]["pageViews"]["current"], 2);
    assert!(body["data"]["stats"].get("sessions").is_none());
    assert!(body["data"]["trend"].as_array().unwrap().len() == 28);
    assert_eq!(body["data"]["reports"].as_object().unwrap().len(), 1);
    let text = body.to_string();
    for private in [
        write_key.as_str(),
        site.as_str(),
        visitor.as_str(),
        "currentOnline",
        "writeKey",
        "domain",
        "news.example.test",
    ] {
        assert!(!text.contains(private), "{private} leaked: {text}");
    }

    for i in 0..10 {
        for _ in 0..2 {
            pageview(&pool, &site, &visitor, &format!("/hidden/{i}"), None).await;
        }
    }
    pageview(&pool, &site, &visitor, "/new", None).await;
    sqlx::query("UPDATE sites SET excluded_paths=ARRAY['/pricing','/hidden/*'] WHERE id=$1::uuid")
        .bind(&site)
        .execute(&pool)
        .await
        .unwrap();
    let (_, filtered) = get_shared(&router, &token, None).await;
    assert!(!filtered.to_string().contains("/pricing"));
    assert!(filtered.to_string().contains("/docs"));
    assert!(filtered.to_string().contains("/new"));
    assert!(!filtered.to_string().contains("/hidden/"));
    assert_eq!(filtered["data"]["stats"]["pageViews"]["current"], 2);
    assert_eq!(
        filtered["data"]["trend"]
            .as_array()
            .unwrap()
            .iter()
            .map(|day| day["pageViews"].as_i64().unwrap())
            .sum::<i64>(),
        2
    );

    // --- Cache isolation: a second link on the same site sees only its own metrics, and an
    // edit to the first link is visible at once, never a stale cached payload.
    let (_, second) = call(
        &router,
        "POST",
        &shares,
        Some(&owner),
        json!({"kind":"embed","metrics":["referrers"],"rangeDays":7,"attribution":false}),
    )
    .await;
    let second_token = second["token"].as_str().unwrap().to_owned();
    let (_, body2) = get_shared(&router, &second_token, None).await;
    assert_eq!(body2["kind"], "embed");
    assert_eq!(body2["attribution"], false);
    assert_eq!(body2["data"]["stats"], json!({}));
    assert!(!body2["data"]["reports"]["referrers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["value"] == "news.example.test"));
    let (_, again) = get_shared(&router, &token, None).await;
    assert!(again["data"]["reports"].get("referrers").is_none());
    let (status, _) = call(
        &router,
        "PATCH",
        &format!("{shares}/{link_id}"),
        Some(&owner),
        json!({"metrics":["sessions"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, edited) = get_shared(&router, &token, None).await;
    assert!(edited["data"]["stats"].get("visitors").is_none());
    assert_eq!(edited["data"]["stats"]["sessions"]["current"], 1);

    // --- Password-protected client link.
    let password = random_secret();
    let (status, client) = call(
        &router,
        "POST",
        &shares,
        Some(&owner),
        json!({"kind":"client","label":"Fixture client","metrics":["visitors"],"rangeDays":30,"password":password}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{client}");
    assert_eq!(client["hasPassword"], true);
    assert!(!client.to_string().contains(&password));
    let client_token = client["token"].as_str().unwrap().to_owned();
    let (status, locked) = get_shared(&router, &client_token, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(locked["locked"], true);
    assert!(locked.get("data").is_none());
    assert!(
        locked.get("siteName").is_none(),
        "nothing is revealed before unlock"
    );
    let unlock = format!("/api/shared/{client_token}/unlock");
    let (status, _) = call(
        &router,
        "POST",
        &unlock,
        None,
        json!({"password": random_secret()}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for _ in 1..10 {
        assert_eq!(
            call(
                &router,
                "POST",
                &unlock,
                None,
                json!({"password":random_secret()})
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        call(&router, "POST", &unlock, None, json!({"password":password}))
            .await
            .0,
        StatusCode::TOO_MANY_REQUESTS
    );
    let (status, unlocked) = call(
        &other_reader,
        "POST",
        &unlock,
        None,
        json!({"password": password}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{unlocked}");
    let access = unlocked["accessToken"].as_str().unwrap().to_owned();
    let (_, open) = get_shared(&router, &client_token, Some(&access)).await;
    assert_eq!(open["locked"], false);
    assert_eq!(open["label"], "Fixture client");
    assert_eq!(open["data"]["stats"]["visitors"]["current"], 1);
    // An unlock for one link never opens another password-protected link.
    let (_, other) = call(
        &router,
        "POST",
        &shares,
        Some(&owner),
        json!({"kind":"client","metrics":["visitors"],"rangeDays":30,"password":random_secret()}),
    )
    .await;
    let (_, other_view) =
        get_shared(&router, other["token"].as_str().unwrap(), Some(&access)).await;
    assert_eq!(other_view["locked"], true);
    // Changing the password invalidates existing unlocks.
    let (status, _) = call(
        &router,
        "PATCH",
        &format!("{shares}/{}", client["id"].as_str().unwrap()),
        Some(&owner),
        json!({"password": random_secret()}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, relocked) = get_shared(&router, &client_token, Some(&access)).await;
    assert_eq!(relocked["locked"], true);

    // --- Expiry.
    sqlx::query("UPDATE share_links SET expires_at=now()-interval '1 minute' WHERE id=$1")
        .bind(Uuid::parse_str(second["id"].as_str().unwrap()).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let (status, _) = get_shared(&router, &second_token, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "expired links stop working");
    let (status, _) = call(
        &router,
        "PATCH",
        &format!("{shares}/{}", second["id"].as_str().unwrap()),
        Some(&owner),
        json!({"expiresAt":null}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, list) = call(&router, "GET", &shares, Some(&owner), json!({})).await;
    assert!(list["shares"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["status"] == "expired"));

    // --- Revocation: only managers of the site may revoke; it takes effect at once.
    let revoke = format!("{shares}/{link_id}/revoke");
    let (status, _) = call(&router, "POST", &revoke, Some(&viewer), json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &router,
        "POST",
        &format!(
            "/api/sites/{}/shares/{link_id}/revoke",
            create_site(&router, &stranger).await.0
        ),
        Some(&stranger),
        json!({}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "links of other sites are invisible"
    );
    let (status, revoked) = call(&router, "POST", &revoke, Some(&owner), json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(revoked["status"], "revoked");
    let (status, _) = get_shared(&router, &token, None).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "revoked links stop even when cached"
    );
    let (status, _) = call(
        &router,
        "PATCH",
        &format!("{shares}/{link_id}"),
        Some(&owner),
        json!({"metrics":["visitors"]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "revocation is permanent");
    let (status, _) = call(
        &router,
        "POST",
        &format!("/api/shared/{token}/unlock"),
        None,
        json!({"password": random_secret()}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // --- Malformed and unknown tokens, and share tokens are not API credentials.
    for bogus in ["nope", &shares_token_like()] {
        let (status, _) = get_shared(&router, bogus, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, _) = call(
        &router,
        "GET",
        &format!("/api/sites/{site}/overview?from=2026-01-01&to=2026-01-02"),
        Some(&client_token),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // --- Deleting the site removes its links.
    let (status, _) = call(
        &router,
        "DELETE",
        &format!("/api/sites/{site}"),
        Some(&owner),
        json!({}),
    )
    .await;
    assert!(status.is_success());
    let (status, _) = get_shared(&router, &client_token, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn milestone_badges_are_opt_in_coarse_cached_and_revocable() {
    let pool = migrated_pool().await;
    let router = app(AppState::new(
        pool.clone(),
        random_secret(),
        random_secret().into_bytes(),
    ))
    .layer(axum::extract::connect_info::MockConnectInfo(
        "192.0.2.9:8000".parse::<std::net::SocketAddr>().unwrap(),
    ));
    let owner = register(&router).await;
    let (viewer, viewer_id) = register_with_id(&router, &pool).await;
    let (site, write_key) = create_site(&router, &owner).await;
    add_member(&pool, &site, viewer_id, "viewer").await;
    // 123 page views from 3 synthetic visitors.
    let visitors: Vec<String> = (0..3)
        .map(|_| format!("fixture-visitor-{}", Uuid::new_v4().simple()))
        .collect();
    for i in 0..123 {
        pageview(&pool, &site, &visitors[i % 3], "/secret-launch-plan", None).await;
    }
    let shares = format!("/api/sites/{site}/shares");
    let badge = |extra: Value| {
        let mut input = json!({"kind":"badge","metrics":["pageViews"],"rangeDays":30});
        input
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        input
    };

    // --- Permissions and validation.
    let (status, _) = call(&router, "POST", &shares, None, badge(json!({}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&router, "POST", &shares, Some(&viewer), badge(json!({}))).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "viewers cannot publish badges"
    );
    for invalid in [
        badge(json!({"metrics":["pages"]})),
        badge(json!({"metrics":["visitors","sessions"]})),
        badge(json!({"password": random_secret()})),
        badge(json!({"precision":"precise"})),
        json!({"kind":"public","metrics":["visitors"],"rangeDays":30,"precision":"exact"}),
    ] {
        let (status, body) = call(&router, "POST", &shares, Some(&owner), invalid.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{invalid} → {body}");
    }

    // --- Milestone (default) badges never reveal the precise total or site data.
    let (status, created) = call(&router, "POST", &shares, Some(&owner), badge(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["precision"], "milestone");
    assert_eq!(created["label"], "page views · 30 days");
    let token = created["token"].as_str().unwrap().to_owned();
    let id = created["id"].as_str().unwrap().to_owned();
    let path = format!("/api/shared/{token}/badge.svg");
    let (status, headers, svg) = raw_text(&router, &path, &[]).await;
    assert_eq!(status, StatusCode::OK, "{svg}");
    assert_eq!(
        headers[header::CONTENT_TYPE],
        "image/svg+xml; charset=utf-8"
    );
    assert_eq!(headers[header::CACHE_CONTROL], "no-cache, max-age=0");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(headers["cross-origin-resource-policy"], "cross-origin");
    assert!(headers[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap()
        .contains("sandbox"));
    assert!(svg.contains(r#"role="img""#));
    assert!(
        svg.contains("page views · 30 days: 100+ page views"),
        "{svg}"
    );
    assert!(svg.contains("Slimlytics"), "attribution is on by default");
    for private in [
        "123",
        write_key.as_str(),
        site.as_str(),
        "secret-launch-plan",
        "example.test",
        visitors[0].as_str(),
    ] {
        assert!(!svg.contains(private), "{private} leaked: {svg}");
    }

    // --- Caching: conditional requests revalidate cheaply with an ETag.
    let etag = headers[header::ETAG].to_str().unwrap().to_owned();
    let (status, _, body) = raw_text(&router, &path, &[("if-none-match", &etag)]).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());

    // --- Badge tokens never unlock the JSON dashboard.
    let (status, _) = get_shared(&router, &token, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // --- Owners can opt in to the exact total and turn attribution off; edits apply at once.
    let (status, changed) = call(
        &router,
        "PATCH",
        &format!("{shares}/{id}"),
        Some(&owner),
        json!({"rangeDays":7}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(changed["label"], "page views · 7 days");
    let (status, edited) = call(
        &router,
        "PATCH",
        &format!("{shares}/{id}"),
        Some(&owner),
        json!({"precision":"exact","attribution":false,"label":"Launch views"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    let (status, _, exact) = raw_text(&router, &path, &[("if-none-match", &etag)]).await;
    assert_eq!(status, StatusCode::OK, "the old ETag no longer matches");
    assert!(exact.contains("Launch views: 123 page views"), "{exact}");
    assert!(!exact.contains("Slimlytics"));
    let (status, _) = call(
        &router,
        "PATCH",
        &format!("{shares}/{id}"),
        Some(&owner),
        json!({"password": random_secret()}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "badges cannot get a password"
    );
    let (status, _) = call(
        &router,
        "PATCH",
        &format!("{shares}/{id}"),
        Some(&owner),
        json!({"metrics":["trend"]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // --- Other link kinds never render as badges.
    let (_, public) = call(
        &router,
        "POST",
        &shares,
        Some(&owner),
        json!({"kind":"public","metrics":["visitors"],"rangeDays":30}),
    )
    .await;
    let public_token = public["token"].as_str().unwrap();
    let (status, _, _) = raw_text(
        &router,
        &format!("/api/shared/{public_token}/badge.svg"),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // --- Revocation is immediate, even for a warm cache and a valid ETag.
    let (status, _) = call(
        &router,
        "POST",
        &format!("{shares}/{id}/revoke"),
        Some(&viewer),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "viewers cannot revoke");
    let (status, _) = call(
        &router,
        "POST",
        &format!("{shares}/{id}/revoke"),
        Some(&owner),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = raw_text(&router, &path, &[("if-none-match", &etag)]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = raw_text(&router, &path, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = raw_text(
        &router,
        &format!("/api/shared/{}/badge.svg", shares_token_like()),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

async fn raw_text(
    router: &Router,
    uri: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, String) {
    let mut builder = Request::builder().method("GET").uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let response = router
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// A well-formed but unissued token (43 URL-safe characters).
fn shares_token_like() -> String {
    let mut value = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    value.truncate(43);
    value
}

async fn pageview(pool: &PgPool, site: &str, visitor: &str, path: &str, referrer: Option<&str>) {
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,
           referrer,referrer_host,device_type)
         VALUES($1::uuid,now()-interval '1 minute',$2,$2,'pageview','https://example.test'||$3,$3,
           CASE WHEN $4::text IS NULL THEN NULL ELSE 'https://'||$4||'/' END,$4,'desktop')",
    )
    .bind(site)
    .bind(visitor)
    .bind(path)
    .bind(referrer)
    .execute(pool)
    .await
    .unwrap();
}

async fn add_member(pool: &PgPool, site: &str, user: Uuid, role: &str) {
    sqlx::query("INSERT INTO site_memberships(site_id,user_id,role) VALUES($1::uuid,$2,$3::membership_role)")
        .bind(site)
        .bind(user)
        .bind(role)
        .execute(pool)
        .await
        .unwrap();
}

async fn register(router: &Router) -> String {
    let email = format!("{}@example.test", Uuid::new_v4().simple());
    let (status, body) = call(
        router,
        "POST",
        "/api/auth/register",
        None,
        json!({"email":email,"password":random_secret()}),
    )
    .await;
    assert!(status.is_success(), "{status}: {body}");
    body["token"].as_str().unwrap().to_owned()
}

async fn register_with_id(router: &Router, pool: &PgPool) -> (String, Uuid) {
    let token = register(router).await;
    let (_, me) = call(router, "GET", "/api/auth/me", Some(&token), json!({})).await;
    let id = Uuid::parse_str(me["id"].as_str().unwrap()).unwrap();
    let _ = pool;
    (token, id)
}

async fn create_site(router: &Router, token: &str) -> (String, String) {
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let (status, body) = call(
        router,
        "POST",
        "/api/sites",
        Some(token),
        json!({"name":domain,"domain":domain,"timezone":"UTC","allowed_origins":[format!("https://{domain}")]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    (
        body["id"].as_str().unwrap().to_owned(),
        body["writeKey"].as_str().unwrap_or_default().to_owned(),
    )
}

async fn get_shared(router: &Router, token: &str, access: Option<&str>) -> (StatusCode, Value) {
    let headers: Vec<(&str, &str)> = access.map(|a| ("x-share-access", a)).into_iter().collect();
    let (status, _, body) = raw(router, "GET", &format!("/api/shared/{token}"), &headers).await;
    (status, body)
}

async fn call(
    router: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let bearer = token.map(|t| format!("Bearer {t}"));
    let mut headers = vec![("content-type", "application/json")];
    if let Some(bearer) = &bearer {
        headers.push(("authorization", bearer));
    }
    let send = !(method == "GET" || method == "DELETE");
    let (status, _, value) = raw_body(router, method, uri, &headers, send.then_some(body)).await;
    (status, value)
}

async fn raw(
    router: &Router,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Value) {
    raw_body(router, method, uri, headers, None).await
}

async fn raw_body(
    router: &Router,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = match body {
        Some(body) => builder.body(Body::from(body.to_string())).unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, value)
}
