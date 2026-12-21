use chrono::NaiveDate;
use serde_json::json;
use slimlytics_backend::seo_tasks::{
    dedupe_key, effective_status, follow_up, task_candidates, SubjectWindow, TaskKind,
};

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

fn opportunities() -> serde_json::Value {
    json!({
        "sources": [
            {
                "source": "google",
                "connected": true,
                "quickWins": [{
                    "query": "Striking  Distance", "clicks": 2.0, "impressions": 900.0,
                    "ctr": 0.002, "position": 7.2, "expectedCtr": 0.029, "ctrGap": 0.027,
                    "potentialClicks": 24.3
                }],
                "risingQueries": [{
                    "query": "brand new", "impressions": 300.0, "clicks": 5.0, "position": 13.4,
                    "growth": null, "previouslyReported": false, "increasePerDay": null
                }],
                "decayingPages": [{
                    "page": "https://x.test/decay", "clicks": 112.0, "previousClicks": 280.0,
                    "clicksPerDay": 4.0, "previousClicksPerDay": 10.0, "lostClicksPerDay": 6.0,
                    "change": -0.6
                }],
                "inactivePages": [{
                    "page": "https://x.test/gone", "previousImpressions": 400.0,
                    "previousClicks": 30.0, "lastSeen": "2026-11-10"
                }],
                "coverage": {"current": {"coveredDays": 28}}
            },
            {"source": "bing", "connected": false, "quickWins": [], "risingQueries": [],
             "decayingPages": [], "inactivePages": [], "coverage": {"current": {"coveredDays": 0}}}
        ]
    })
}

fn landings() -> serde_json::Value {
    json!({
        "competingPages": [{
            "query": "pricing", "impressions": 1000.0, "clicks": 10.0,
            "primaryPage": "https://x.test/pricing",
            "pages": [{"page": "https://x.test/pricing"}, {"page": "https://x.test/plans"}],
            "estimate": {"incrementalClicks": 40.0}
        }],
        "weakLandings": [{
            "query": "export csv", "page": "https://x.test/blog", "clicks": 1.0,
            "impressions": 500.0, "position": 6.0, "estimate": {"incrementalClicks": 18.0}
        }]
    })
}

#[test]
fn every_finding_becomes_a_prioritised_candidate_with_support_and_an_action() {
    let tasks = task_candidates(&opportunities(), Some(&landings()));
    let kinds: Vec<TaskKind> = tasks.iter().map(|task| task.kind).collect();
    assert_eq!(
        kinds,
        vec![
            TaskKind::DecayingPage,
            TaskKind::CompetingPages,
            TaskKind::InactivePage,
            TaskKind::QuickWin,
            TaskKind::WeakLanding,
            TaskKind::RisingQuery,
        ],
        "ranked by potential clicks"
    );
    let quick = tasks.iter().find(|t| t.kind == TaskKind::QuickWin).unwrap();
    assert_eq!(quick.source, "google");
    assert_eq!(quick.subject, "Striking  Distance");
    assert!((quick.potential_clicks - 24.3).abs() < 1e-9);
    assert_eq!(quick.supporting_queries, vec!["Striking  Distance"]);
    assert!(!quick.recommended_action.is_empty());

    let competing = tasks
        .iter()
        .find(|t| t.kind == TaskKind::CompetingPages)
        .unwrap();
    assert_eq!(
        competing.supporting_pages,
        vec!["https://x.test/pricing", "https://x.test/plans"]
    );
    let decay = tasks
        .iter()
        .find(|t| t.kind == TaskKind::DecayingPage)
        .unwrap();
    assert!(
        (decay.potential_clicks - 6.0 * 28.0).abs() < 1e-9,
        "lost clicks over the period"
    );
    // Rising query: benchmark CTR at its position on its impressions, minus clicks, floored at 0.
    let rising = tasks
        .iter()
        .find(|t| t.kind == TaskKind::RisingQuery)
        .unwrap();
    assert!(rising.potential_clicks >= 0.0);

    // Recommendations describe work, never promise a result.
    for task in &tasks {
        let text = task.recommended_action.to_lowercase();
        for causal in ["will increase", "will recover", "guarantee", "caused"] {
            assert!(!text.contains(causal), "{text}");
        }
    }
}

#[test]
fn candidates_without_landings_or_with_missing_fields_are_skipped_not_invented() {
    let report = json!({"sources": [{"source": "google", "quickWins": [{"clicks": 1.0}],
        "risingQueries": [], "decayingPages": [], "inactivePages": []}]});
    assert!(task_candidates(&report, None).is_empty());
    assert!(task_candidates(&json!({}), None).is_empty());
}

#[test]
fn dedupe_keys_collapse_case_whitespace_and_trailing_slashes_per_engine_and_kind() {
    assert_eq!(
        dedupe_key("google", TaskKind::QuickWin, " Striking  Distance "),
        dedupe_key("google", TaskKind::QuickWin, "striking distance")
    );
    assert_eq!(
        dedupe_key("google", TaskKind::DecayingPage, "https://X.test/a/"),
        dedupe_key("google", TaskKind::DecayingPage, "https://x.test/a")
    );
    assert_ne!(
        dedupe_key("google", TaskKind::QuickWin, "a"),
        dedupe_key("bing", TaskKind::QuickWin, "a")
    );
    assert_ne!(
        dedupe_key("google", TaskKind::QuickWin, "a"),
        dedupe_key("google", TaskKind::RisingQuery, "a")
    );
}

#[test]
fn page_paths_preserve_case() {
    for (kind, prefix) in [
        (TaskKind::InactivePage, ""),
        (TaskKind::DecayingPage, ""),
        (TaskKind::WeakLanding, "Buy → "),
    ] {
        let key = |s: &str| dedupe_key("google", kind, &format!("{prefix}{s}"));
        assert_ne!(key("https://x.test/Product"), key("https://x.test/product"));
        assert_eq!(key("HTTPS://X.test/Product"), key("https://x.test/Product"));
    }
}

#[test]
fn tasks_require_analytics_scopes() {
    use slimlytics_backend::agent::{required_scope, ANALYTICS_READ, ANALYTICS_WRITE};
    assert_eq!(
        required_scope("GET", "/api/sites/id/seo-tasks"),
        ANALYTICS_READ
    );
    assert_eq!(
        required_scope("PATCH", "/api/sites/id/seo-tasks/task"),
        ANALYTICS_WRITE
    );
    assert_eq!(
        required_scope("POST", "/api/sites/id/seo-tasks/refresh"),
        ANALYTICS_WRITE
    );
}

#[test]
fn normalized_duplicates_keep_the_highest_priority() {
    let report = json!({"sources":[{"source":"google","quickWins":[
        {"query":"SEO", "potentialClicks":2}, {"query":"seo", "potentialClicks":10}
    ]}]});
    let tasks = task_candidates(&report, None);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].potential_clicks, 10.0);
    assert!(dedupe_key("google", TaskKind::QuickWin, &"a".repeat(4000)).len() < 100);
}

#[test]
fn snoozes_expire_back_to_open() {
    assert_eq!(
        effective_status("snoozed", Some(date(25)), date(20)),
        "snoozed"
    );
    assert_eq!(
        effective_status("snoozed", Some(date(20)), date(20)),
        "open"
    );
    assert_eq!(effective_status("snoozed", None, date(20)), "open");
    assert_eq!(effective_status("dismissed", None, date(20)), "dismissed");
    assert_eq!(effective_status("completed", None, date(20)), "completed");
}

fn window(clicks: f64, impressions: f64, covered: usize, days: usize) -> SubjectWindow {
    SubjectWindow {
        from: date(1),
        to: date(days as u32),
        days,
        covered_days: covered,
        clicks,
        impressions,
        position: Some(8.0),
    }
}

#[test]
fn follow_up_compares_per_covered_day_and_never_claims_cause() {
    let result = follow_up(&window(28.0, 2800.0, 28, 28), &window(56.0, 2800.0, 28, 28));
    assert_eq!(result["status"], "measured");
    assert_eq!(result["before"]["clicksPerDay"], 1.0);
    assert_eq!(result["after"]["clicksPerDay"], 2.0);
    assert_eq!(result["change"]["clicksPerDay"], 1.0);
    assert_eq!(result["change"]["clicksPerDayRatio"], 1.0);
    assert_eq!(result["interpretation"], "observational");
    let note = result["note"].as_str().unwrap().to_lowercase();
    assert!(note.contains("not") && note.contains("cause"), "{note}");
}

#[test]
fn elapsed_follow_up_requires_eighty_percent_subject_coverage() {
    let before = window(28.0, 2800.0, 28, 28);
    for covered in [10, 22] {
        let result = follow_up(&before, &window(10.0, 100.0, covered, 28));
        assert_eq!(result["status"], "insufficientData");
        assert!(result["change"].is_null());
    }
    let synced = follow_up(&before, &window(23.0, 230.0, 23, 28));
    assert_eq!(synced["status"], "measured");
}

#[test]
fn follow_up_waits_for_enough_covered_days_after_completion() {
    let result = follow_up(&window(28.0, 2800.0, 28, 28), &window(2.0, 100.0, 3, 3));
    assert_eq!(result["status"], "pending");
    assert!(result["change"].is_null());
    let result = follow_up(&window(0.0, 0.0, 0, 28), &window(56.0, 2800.0, 28, 28));
    assert_eq!(result["status"], "insufficientData");
    assert!(result["change"].is_null());
}

mod database {
    use axum::{
        body::{to_bytes, Body},
        http::{header, Request, StatusCode},
        Router,
    };
    use chrono::{Duration, Utc};
    use serde_json::{json, Value};
    use slimlytics_backend::{app, AppState};
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;
    use uuid::Uuid;

    fn random_secret() -> String {
        format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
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

    fn request(method: &str, uri: &str, token: Option<&str>, body: Value) -> Request<Body> {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        builder.body(Body::from(body.to_string())).unwrap()
    }

    async fn register(router: &Router) -> (String, String) {
        let email = format!("{}@example.test", Uuid::new_v4().simple());
        let (status, body) = send(
            router,
            request(
                "POST",
                "/api/auth/register",
                None,
                json!({"email": email, "password": random_secret()}),
            ),
        )
        .await;
        assert!(status.is_success(), "{status}: {body}");
        (body["token"].as_str().unwrap().to_owned(), email)
    }

    /// Refreshing turns findings into persisted tasks, a second refresh deduplicates them, and
    /// snooze/dismiss/complete are recorded in history. Viewers can read but not change tasks;
    /// strangers and anonymous callers see nothing.
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
    async fn tasks_persist_deduplicate_and_track_history_with_permissions() {
        let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
        let pool = PgPoolOptions::new().connect(&url).await.unwrap();
        sqlx::migrate!("../migrations").run(&pool).await.unwrap();
        let router = app(AppState::new(
            pool.clone(),
            random_secret(),
            random_secret().into_bytes(),
        ));
        let (owner, _) = register(&router).await;
        let (viewer, _) = register(&router).await;
        let (stranger, _) = register(&router).await;
        let domain = format!("{}.example.test", Uuid::new_v4().simple());
        let (status, site) = send(
            &router,
            request(
                "POST",
                "/api/sites",
                Some(&owner),
                json!({"name": domain, "domain": domain, "timezone": "UTC"}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{site}");
        let site_id: Uuid = site["id"].as_str().unwrap().parse().unwrap();
        let owner_id: Uuid =
            sqlx::query_scalar("SELECT user_id FROM site_memberships WHERE site_id=$1 LIMIT 1")
                .bind(site_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        let (_, me) = send(
            &router,
            request("GET", "/api/auth/me", Some(&viewer), Value::Null),
        )
        .await;
        let viewer_id: Uuid = me["id"]
            .as_str()
            .or(me["user"]["id"].as_str())
            .unwrap()
            .parse()
            .unwrap();
        sqlx::query("INSERT INTO site_memberships(site_id,user_id,role) VALUES ($1,$2,'viewer')")
            .bind(site_id)
            .bind(viewer_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO search_console_integrations(site_id,property_url,refresh_token_encrypted,connected_by)
             VALUES ($1,'sc-domain:example.test',$2,$3)",
        )
        .bind(site_id)
        .bind(random_secret())
        .bind(owner_id)
        .execute(&pool)
        .await
        .unwrap();

        let to = Utc::now().date_naive() - Duration::days(3);
        let from = to - Duration::days(27);
        sqlx::query(
            "INSERT INTO search_console_metrics(site_id,metric_date,query,page,country,device,clicks,impressions,ctr,position)
             SELECT $1, $2::date - n, 'striking distance', 'https://x.test/a?token=secret', 'usa', 'DESKTOP', 0.1, 40, 0.0025, 7
             FROM generate_series(0,55) n",
        )
        .bind(site_id)
        .bind(to)
        .execute(&pool)
        .await
        .unwrap();

        let base = format!("/api/sites/{site_id}/seo-tasks");
        let refresh = format!("{base}/refresh?from={from}&to={to}");
        let (status, _) = send(&router, request("POST", &refresh, None, Value::Null)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = send(
            &router,
            request("POST", &refresh, Some(&stranger), Value::Null),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(
            &router,
            request("POST", &refresh, Some(&viewer), Value::Null),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        let (status, body) = send(
            &router,
            request("POST", &refresh, Some(&owner), Value::Null),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let tasks = body["tasks"].as_array().unwrap();
        let quick: Vec<&Value> = tasks.iter().filter(|t| t["kind"] == "quickWin").collect();
        assert_eq!(quick.len(), 1, "{body}");
        let task = quick[0].clone();
        assert_eq!(task["subject"], "striking distance");
        assert_eq!(task["status"], "open");
        assert_eq!(task["occurrences"], 1);
        assert!(task["potentialClicks"].as_f64().unwrap() > 0.0);
        assert!(!body.to_string().contains("secret"), "redacted: {body}");

        // A later period with the same finding updates the same task instead of adding one.
        let later = format!(
            "{base}/refresh?from={}&to={}",
            from + Duration::days(1),
            to + Duration::days(1)
        );
        let (_, body) = send(&router, request("POST", &later, Some(&owner), Value::Null)).await;
        let quick: Vec<&Value> = body["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["kind"] == "quickWin")
            .collect();
        assert_eq!(quick.len(), 1);
        assert_eq!(quick[0]["id"], task["id"]);
        assert_eq!(quick[0]["occurrences"], 2);
        // Refreshing the same period again is idempotent.
        let (_, body) = send(&router, request("POST", &later, Some(&owner), Value::Null)).await;
        let again = body["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == task["id"])
            .unwrap()
            .clone();
        assert_eq!(again["occurrences"], 2);
        let (_, older) = send(
            &router,
            request("POST", &refresh, Some(&owner), Value::Null),
        )
        .await;
        let stored = older["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == task["id"])
            .unwrap();
        assert_eq!(stored["evidence"], again["evidence"]);

        let task_uri = format!("{base}/{}", task["id"].as_str().unwrap());
        let (status, _) = send(
            &router,
            request(
                "PATCH",
                &task_uri,
                Some(&viewer),
                json!({"action": "dismiss"}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = send(
            &router,
            request(
                "PATCH",
                &task_uri,
                Some(&owner),
                json!({"action": "explode"}),
            ),
        )
        .await;
        assert!(status.is_client_error(), "{status}");
        let (status, _) = send(
            &router,
            request(
                "PATCH",
                &task_uri,
                Some(&owner),
                json!({"action": "snooze", "days": 0}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, body) = send(
            &router,
            request(
                "PATCH",
                &task_uri,
                Some(&owner),
                json!({"action": "snooze", "days": 14, "note": "after launch"}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "snoozed");
        assert!(body["snoozedUntil"].is_string());

        let (status, body) = send(
            &router,
            request(
                "PATCH",
                &task_uri,
                Some(&owner),
                json!({"action": "complete"}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "completed");

        // Viewers can read details, history and the follow-up comparison.
        let (status, detail) = send(
            &router,
            request("GET", &task_uri, Some(&viewer), Value::Null),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        let actions: Vec<&str> = detail["history"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["action"].as_str().unwrap())
            .collect();
        assert_eq!(actions, vec!["created", "detected", "snoozed", "completed"]);
        assert_eq!(detail["history"][2]["note"], "after launch");
        assert!(
            detail["followUp"]["before"]["coveredDays"]
                .as_u64()
                .unwrap()
                > 0
        );
        assert_eq!(detail["followUp"]["status"], "pending");
        assert_eq!(detail["followUp"]["interpretation"], "observational");

        // A completed task that is detected in a period ending before completion stays completed.
        sqlx::query("UPDATE search_console_metrics SET query=upper(query) WHERE site_id=$1")
            .bind(site_id)
            .execute(&pool)
            .await
            .unwrap();
        let (_, body) = send(&router, request("POST", &later, Some(&owner), Value::Null)).await;
        let same = body["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == task["id"])
            .unwrap()
            .clone();
        assert_eq!(same["status"], "completed");
        let pinned = same["supportingQueries"].clone();

        // Daily Bing totals are not evidence that the subject was reported weekly.
        sqlx::query("INSERT INTO bing_webmaster_integrations(site_id,site_url,api_key_encrypted,connected_by) VALUES ($1,'https://x.test',$2,$3)")
            .bind(site_id).bind(random_secret()).bind(owner_id).execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO bing_webmaster_metrics(site_id,metric_date,kind,value,clicks,impressions)
            SELECT $1,$2::date-n,'total','',10,100 FROM generate_series(1,28) n
            UNION ALL SELECT $1,$2::date-28,'query','example',7,70",
        )
        .bind(site_id)
        .bind(Utc::now().date_naive())
        .execute(&pool)
        .await
        .unwrap();
        let bing: Uuid = sqlx::query_scalar("INSERT INTO seo_tasks(site_id,source,kind,dedupe_key,subject,supporting_queries,recommended_action,first_period_to,last_period_from,last_period_to)
            VALUES ($1,'bing','quickWin','test','example',ARRAY['example'],'review',$2,$3,$2) RETURNING id")
            .bind(site_id).bind(to).bind(from).fetch_one(&pool).await.unwrap();
        let uri = format!("{base}/{bing}");
        for expected in ["insufficientData", "pending"] {
            let (status, _) = send(
                &router,
                request("PATCH", &uri, Some(&owner), json!({"action":"complete"})),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            let (_, result) = send(&router, request("GET", &uri, Some(&owner), Value::Null)).await;
            assert_eq!(result["followUp"]["status"], expected);
            if expected == "insufficientData" {
                // A new baseline requires an explicit reopen, not a completion retry.
                let (status, reopened) = send(
                    &router,
                    request("PATCH", &uri, Some(&owner), json!({"action":"reopen"})),
                )
                .await;
                assert_eq!(status, StatusCode::OK);
                assert_eq!(reopened["status"], "open");
                sqlx::query("INSERT INTO bing_webmaster_metrics(site_id,metric_date,kind,value,clicks,impressions)
                    SELECT $1,$2::date-n,'query','example',7,70 FROM generate_series(7,21,7) n")
                    .bind(site_id).bind(Utc::now().date_naive()).execute(&pool).await.unwrap();
            }
        }
        sqlx::query("DELETE FROM bing_webmaster_integrations WHERE site_id=$1")
            .bind(site_id)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(pinned, task["supportingQueries"]);
        assert_eq!(same["subject"], task["subject"]);

        let (status, list) = send(
            &router,
            request(
                "GET",
                &format!("{base}?status=completed"),
                Some(&viewer),
                Value::Null,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(list["canEdit"], false);
        let id: Uuid = task["id"].as_str().unwrap().parse().unwrap();
        sqlx::query("UPDATE seo_tasks SET completed_at=now()-interval '31 days', supporting_queries=ARRAY['unreported'] WHERE id=$1")
            .bind(id).execute(&pool).await.unwrap();
        let (_, missing) = send(
            &router,
            request("GET", &task_uri, Some(&owner), Value::Null),
        )
        .await;
        // Same end date, but the selected range is now entirely after completion.
        let _ = send(&router, request("POST", &later, Some(&owner), Value::Null)).await;
        let (_, reopened) = send(
            &router,
            request("GET", &task_uri, Some(&owner), Value::Null),
        )
        .await;
        assert_eq!(reopened["status"], "open");
        assert_eq!(reopened["occurrences"], 2);
        assert_eq!(reopened["history"][4]["action"], "recurred");
        assert_eq!(missing["followUp"]["status"], "insufficientData");
        assert!(missing["followUp"]["after"]["clicks"].is_null());
        assert!(missing["followUp"]["change"].is_null());
        let (status, _) = send(
            &router,
            request(
                "GET",
                &format!("{base}?status=bogus"),
                Some(&owner),
                Value::Null,
            ),
        )
        .await;
        assert!(status.is_client_error());
        let (status, _) = send(
            &router,
            request("GET", &task_uri, Some(&stranger), Value::Null),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        // A task id from another site is not found through this site.
        let other = format!(
            "/api/sites/{}/seo-tasks/{}",
            Uuid::new_v4(),
            task["id"].as_str().unwrap()
        );
        let (status, _) = send(&router, request("GET", &other, Some(&owner), Value::Null)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, body) = send(
            &router,
            request(
                "PATCH",
                &task_uri,
                Some(&owner),
                json!({"action": "reopen"}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, body) = send(
            &router,
            request(
                "PATCH",
                &task_uri,
                Some(&owner),
                json!({"action": "dismiss"}),
            ),
        )
        .await;
        assert_eq!(body["status"], "dismissed");
        // Dismissed findings stay dismissed when detected again.
        let (_, body) = send(&router, request("POST", &later, Some(&owner), Value::Null)).await;
        let same = body["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == task["id"])
            .unwrap()
            .clone();
        assert_eq!(same["status"], "dismissed");

        sqlx::query("DELETE FROM search_console_integrations WHERE site_id=$1")
            .bind(site_id)
            .execute(&pool)
            .await
            .unwrap();
        let (status, _) = send(
            &router,
            request("GET", &task_uri, Some(&owner), Value::Null),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        sqlx::query("DELETE FROM sites WHERE id=$1")
            .bind(site_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
    async fn first_measured_follow_up_survives_metric_pruning_and_resets_on_reopen() {
        let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
        let pool = PgPoolOptions::new().connect(&url).await.unwrap();
        sqlx::migrate!("../migrations").run(&pool).await.unwrap();
        let router = app(AppState::new(
            pool.clone(),
            random_secret(),
            random_secret().into_bytes(),
        ));
        let (owner, _) = register(&router).await;
        let domain = format!("{}.example.test", Uuid::new_v4().simple());
        let (_, site) = send(
            &router,
            request(
                "POST",
                "/api/sites",
                Some(&owner),
                json!({"name": domain, "domain": domain, "timezone": "UTC"}),
            ),
        )
        .await;
        let site_id: Uuid = site["id"].as_str().unwrap().parse().unwrap();
        let completed = Utc::now().date_naive() - Duration::days(29);
        let baseline = json!({
            "from": completed - Duration::days(28), "to": completed - Duration::days(1),
            "days": 28, "coveredDays": 28, "clicks": 28.0, "impressions": 280.0,
            "position": 5.0
        });
        let task: Uuid = sqlx::query_scalar(
            "INSERT INTO seo_tasks(site_id,source,kind,dedupe_key,subject,supporting_queries,
                 recommended_action,first_period_to,last_period_from,last_period_to,status,
                 completed_at,baseline)
             VALUES ($1,'google','quickWin','retained-follow-up','retained',ARRAY['retained'],
                 'review',$2,$2,$2,'completed',now()-interval '29 days',$3) RETURNING id",
        )
        .bind(site_id)
        .bind(completed)
        .bind(baseline)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO search_console_metrics(site_id,metric_date,query,page,country,device,
                 clicks,impressions,ctr,position)
             SELECT $1,$2::date-n,'retained','https://x.test/retained','usa','DESKTOP',2,20,.1,4
             FROM generate_series(1,28) n",
        )
        .bind(site_id)
        .bind(Utc::now().date_naive())
        .execute(&pool)
        .await
        .unwrap();
        let uri = format!("/api/sites/{site_id}/seo-tasks/{task}");
        let first_request = send(&router, request("GET", &uri, Some(&owner), Value::Null));
        let second_request = send(&router, request("GET", &uri, Some(&owner), Value::Null));
        let ((status, first), (other_status, other)) = tokio::join!(first_request, second_request);
        assert_eq!(status, StatusCode::OK, "{first}");
        assert_eq!(other_status, StatusCode::OK, "{other}");
        assert_eq!(first["followUp"]["status"], "measured");
        assert_eq!(other["followUp"], first["followUp"]);

        sqlx::query("DELETE FROM search_console_metrics WHERE site_id=$1")
            .bind(site_id)
            .execute(&pool)
            .await
            .unwrap();
        let (_, retained) = send(&router, request("GET", &uri, Some(&owner), Value::Null)).await;
        assert_eq!(retained["followUp"], first["followUp"]);

        let (status, retry) = send(
            &router,
            request("PATCH", &uri, Some(&owner), json!({"action":"complete"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(retry["completedAt"], first["completedAt"]);
        let (_, detail) = send(&router, request("GET", &uri, Some(&owner), Value::Null)).await;
        assert_eq!(detail["followUp"], first["followUp"]);
        assert_eq!(detail["history"], first["history"]);

        let (_, reopened) = send(
            &router,
            request("PATCH", &uri, Some(&owner), json!({"action":"reopen"})),
        )
        .await;
        assert_eq!(reopened["status"], "open");
        let stored: Option<Value> =
            sqlx::query_scalar("SELECT measured_follow_up FROM seo_tasks WHERE id=$1")
                .bind(task)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(
            stored.is_none(),
            "reopen must discard the prior completion's result"
        );
    }
}
