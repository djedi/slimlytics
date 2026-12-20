use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use slimlytics_backend::{app, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

/// Favorites and named portfolios are private to each user, only hold sites the user is a
/// member of, and lose a site as soon as its membership is removed.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn favorites_and_portfolios_are_per_user_and_follow_memberships() {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    let router = app(AppState::new(
        pool.clone(),
        random_secret(),
        random_secret().into_bytes(),
    ));

    let alice = register(&router).await;
    let bob = register(&router).await;
    let a1 = create_site(&router, &alice).await;
    let a2 = create_site(&router, &alice).await;
    let b1 = create_site(&router, &bob).await;

    // Empty to start.
    let (status, body) = call(&router, "GET", "/api/portfolio", &alice, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"favorites": [], "groups": []}));

    // Pin and unpin; pinning twice is idempotent.
    for _ in 0..2 {
        let (status, _) = call(
            &router,
            "PUT",
            &format!("/api/sites/{a1}/favorite"),
            &alice,
            json!({}),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let (_, body) = call(&router, "GET", "/api/portfolio", &alice, json!({})).await;
    assert_eq!(body["favorites"], json!([a1]));

    // Cannot pin someone else's site, or an unknown one: both look like 404.
    let (status, _) = call(
        &router,
        "PUT",
        &format!("/api/sites/{b1}/favorite"),
        &alice,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &router,
        "PUT",
        &format!("/api/sites/{}/favorite", Uuid::new_v4()),
        &alice,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Groups: validation.
    let (status, _) = call(
        &router,
        "POST",
        "/api/portfolios",
        &alice,
        json!({"name":"  ","siteIds":[]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &router,
        "POST",
        "/api/portfolios",
        &alice,
        json!({"name":"x".repeat(81),"siteIds":[]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &router,
        "POST",
        "/api/portfolios",
        &alice,
        json!({"name":"Clients","siteIds":[a1, b1]}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "foreign sites cannot be grouped"
    );

    let (status, group) = call(
        &router,
        "POST",
        "/api/portfolios",
        &alice,
        json!({"name":" Clients ","siteIds":[a1, a2, a1]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{group}");
    assert_eq!(group["name"], "Clients");
    assert_eq!(sorted(&group["siteIds"]), sorted(&json!([a1, a2])));
    let group_id = group["id"].as_str().unwrap().to_owned();
    let (status, _) = call(
        &router,
        "POST",
        "/api/portfolios",
        &alice,
        json!({"name":"clients","siteIds":[]}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "names are unique per user, ignoring case"
    );

    // Bob may reuse the name and sees none of Alice's data.
    let (status, _) = call(
        &router,
        "POST",
        "/api/portfolios",
        &bob,
        json!({"name":"Clients","siteIds":[b1]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, bobs) = call(&router, "GET", "/api/portfolio", &bob, json!({})).await;
    assert_eq!(bobs["favorites"], json!([]));
    assert_eq!(bobs["groups"].as_array().unwrap().len(), 1);
    assert_eq!(bobs["groups"][0]["siteIds"], json!([b1]));
    let group_path = format!("/api/portfolios/{group_id}");
    let (status, _) = call(&router, "PATCH", &group_path, &bob, json!({"name":"Mine"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&router, "DELETE", &group_path, &bob, json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Rename and replace membership.
    let (status, updated) = call(
        &router,
        "PATCH",
        &group_path,
        &alice,
        json!({"name":"Retainers","siteIds":[a2]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["name"], "Retainers");
    assert_eq!(updated["siteIds"], json!([a2]));
    let (status, _) = call(
        &router,
        "PATCH",
        &group_path,
        &alice,
        json!({"siteIds":[b1]}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Shared site: Bob gains viewer access to a1, groups it, then loses access.
    let bob_user = user_id(&router, &bob).await;
    share(&pool, &a1, bob_user).await;
    let (status, _) = call(
        &router,
        "PUT",
        &format!("/api/sites/{a1}/favorite"),
        &bob,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "viewers may pin");
    let (status, shared) = call(
        &router,
        "POST",
        "/api/portfolios",
        &bob,
        json!({"name":"Shared","siteIds":[a1]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{shared}");
    sqlx::query("DELETE FROM site_memberships WHERE site_id=$1 AND user_id=$2")
        .bind(Uuid::parse_str(&a1).unwrap())
        .bind(bob_user)
        .execute(&pool)
        .await
        .unwrap();
    let (_, bobs) = call(&router, "GET", "/api/portfolio", &bob, json!({})).await;
    assert_eq!(
        bobs["favorites"],
        json!([]),
        "removed membership drops the pin"
    );
    let shared_group = bobs["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == "Shared")
        .unwrap();
    assert_eq!(shared_group["siteIds"], json!([]), "group survives, empty");
    // Alice's pin on the same site is untouched.
    let (_, alices) = call(&router, "GET", "/api/portfolio", &alice, json!({})).await;
    assert_eq!(alices["favorites"], json!([a1]));

    // Deleting a site removes it everywhere.
    let (status, _) = call(
        &router,
        "DELETE",
        &format!("/api/sites/{a2}"),
        &alice,
        json!({}),
    )
    .await;
    assert!(status.is_success(), "{status}");
    let (_, alices) = call(&router, "GET", "/api/portfolio", &alice, json!({})).await;
    assert_eq!(alices["groups"][0]["siteIds"], json!([]));

    // Unpin, delete group.
    let (status, _) = call(
        &router,
        "DELETE",
        &format!("/api/sites/{a1}/favorite"),
        &alice,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&router, "DELETE", &group_path, &alice, json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, alices) = call(&router, "GET", "/api/portfolio", &alice, json!({})).await;
    assert_eq!(alices, json!({"favorites": [], "groups": []}));

    // Unauthenticated callers are refused.
    let (status, _) = call_with(&router, "GET", "/api/portfolio", None, json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn sorted(value: &Value) -> Vec<String> {
    let mut items: Vec<String> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    items.sort();
    items
}

async fn share(pool: &PgPool, site: &str, user: Uuid) {
    sqlx::query("INSERT INTO site_memberships(site_id,user_id,role) VALUES($1,$2,'viewer')")
        .bind(Uuid::parse_str(site).unwrap())
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
}

async fn user_id(router: &Router, token: &str) -> Uuid {
    let (_, me) = call(router, "GET", "/api/auth/me", token, json!({})).await;
    let id = me["id"]
        .as_str()
        .or_else(|| me["user"]["id"].as_str())
        .unwrap();
    Uuid::parse_str(id).unwrap()
}

async fn register(router: &Router) -> String {
    let email = format!("{}@example.test", Uuid::new_v4().simple());
    let (status, body) = call_with(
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

async fn create_site(router: &Router, token: &str) -> String {
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let (status, body) = call(
        router,
        "POST",
        "/api/sites",
        token,
        json!({"name":domain,"domain":domain,"timezone":"UTC","allowed_origins":[format!("https://{domain}")]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_owned()
}

async fn call(
    router: &Router,
    method: &str,
    uri: &str,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    call_with(router, method, uri, Some(token), body).await
}

async fn call_with(
    router: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let request = if method == "GET" || method == "DELETE" || (method == "PUT" && body == json!({}))
    {
        builder.body(Body::empty()).unwrap()
    } else {
        builder.body(Body::from(body.to_string())).unwrap()
    };
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
