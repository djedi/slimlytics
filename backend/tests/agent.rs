use slimlytics_backend::agent::{
    required_scope, validate_idempotency_key, validate_scopes, ANALYTICS_READ, ANALYTICS_WRITE,
    INTEGRATIONS_WRITE, SITES_READ, SITES_WRITE,
};

#[test]
fn validates_agent_token_scopes() {
    assert_eq!(
        validate_scopes(&[ANALYTICS_READ.to_string(), ANALYTICS_WRITE.to_string()]).unwrap(),
        vec![ANALYTICS_READ.to_string(), ANALYTICS_WRITE.to_string()]
    );
    assert!(validate_scopes(&["admin".to_string()]).is_err());
    assert!(validate_scopes(&[]).is_err());
}

#[test]
fn validates_stable_idempotency_keys() {
    assert_eq!(
        validate_idempotency_key("campaign-agent:550e8400-e29b-41d4-a716-446655440000").unwrap(),
        "campaign-agent:550e8400-e29b-41d4-a716-446655440000"
    );
    assert!(validate_idempotency_key("short").is_err());
    assert!(validate_idempotency_key("unsafe key\n").is_err());
}

#[test]
fn maps_rest_operations_to_least_privilege_scopes() {
    assert_eq!(
        required_scope("GET", "/api/portfolio/attention"),
        ANALYTICS_READ
    );
    assert_eq!(required_scope("GET", "/api/sites"), SITES_READ);
    assert_eq!(required_scope("GET", "/api/sites/summary"), ANALYTICS_READ);
    assert_eq!(
        required_scope("DELETE", "/api/account/tokens/current"),
        SITES_READ
    );
    assert_eq!(
        required_scope("GET", "/api/sites/id/overview"),
        ANALYTICS_READ
    );
    assert_eq!(
        required_scope("POST", "/api/sites/id/funnels"),
        ANALYTICS_WRITE
    );
    assert_eq!(
        required_scope("POST", "/api/sites/id/report-subscriptions"),
        ANALYTICS_WRITE
    );
    assert_eq!(
        required_scope("DELETE", "/api/sites/id/integrations/search-console"),
        INTEGRATIONS_WRITE
    );
    assert_eq!(
        required_scope("GET", "/api/sites/id/conversions"),
        ANALYTICS_READ
    );
    assert_eq!(
        required_scope("POST", "/api/sites/id/goals"),
        ANALYTICS_WRITE
    );
    assert_eq!(required_scope("DELETE", "/api/sites/id"), SITES_WRITE);
}

#[test]
fn new_keys_need_an_explicit_site_choice() {
    use slimlytics_backend::agent::validate_site_selection;
    use uuid::Uuid;
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let mut sorted = vec![a, b];
    sorted.sort();
    assert_eq!(
        validate_site_selection(Some(&[b, a, b]), None).unwrap(),
        Some(sorted)
    );
    assert_eq!(
        validate_site_selection(Some(&[a]), Some(false)).unwrap(),
        Some(vec![a])
    );
    assert_eq!(validate_site_selection(None, Some(true)).unwrap(), None);
    assert!(validate_site_selection(None, None).is_err());
    assert!(validate_site_selection(None, Some(false)).is_err());
    assert!(validate_site_selection(Some(&[]), None).is_err());
    assert!(validate_site_selection(Some(&[a]), Some(true)).is_err());
    let too_many: Vec<Uuid> = (0..201).map(|_| Uuid::new_v4()).collect();
    assert!(validate_site_selection(Some(&too_many), None).is_err());
}

#[test]
fn site_limited_keys_reach_only_their_sites_paths() {
    use slimlytics_backend::agent::{path_target, site_limited_path_allowed, PathTarget};
    use uuid::Uuid;
    let id = Uuid::new_v4();
    assert_eq!(
        path_target(&format!("/api/sites/{id}")),
        PathTarget::Site(id)
    );
    assert_eq!(
        path_target(&format!("/api/sites/{id}/reports/pages")),
        PathTarget::Site(id)
    );
    for other in [
        "/api/sites",
        "/api/sites/summary",
        "/api/sites/ensure",
        "/api/portfolio",
    ] {
        assert_eq!(path_target(other), PathTarget::Other, "{other}");
    }
    assert!(site_limited_path_allowed("GET", "/api/sites"));
    assert!(site_limited_path_allowed(
        "DELETE",
        "/api/account/tokens/current"
    ));
    assert!(!site_limited_path_allowed("POST", "/api/sites"));
    assert!(!site_limited_path_allowed("GET", "/api/sites/summary"));
    assert!(!site_limited_path_allowed(
        "GET",
        "/api/portfolio/attention"
    ));
    assert!(!site_limited_path_allowed("GET", "/api/account/tokens"));
}

#[test]
fn audit_records_are_redacted() {
    use slimlytics_backend::agent::{argument_keys, audit_action};
    use uuid::Uuid;
    let id = Uuid::new_v4();
    let path = format!("/api/sites/{id}/goals/{}?q=secret", Uuid::new_v4());
    assert_eq!(audit_action("GET", &path), "GET /api/sites/{id}/goals/{id}");
    let probe = Uuid::new_v4().to_string();
    let keys = argument_keys(&serde_json::json!({"siteId": id, "query": probe}));
    assert_eq!(keys, vec!["query", "siteId"]);
    assert!(argument_keys(&serde_json::json!("x")).is_empty());
}
