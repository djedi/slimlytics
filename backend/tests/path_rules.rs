use slimlytics_backend::path_rules::{normalize_pattern, path_excluded, path_matches};

#[test]
fn wildcards_match_any_run_of_characters() {
    assert!(path_matches("/admin-*", "/admin-google/"));
    assert!(path_matches("/admin-*", "/admin-"));
    assert!(!path_matches("/admin-*", "/admin/"));
    assert!(path_matches("/app/*", "/app/budgets/1/"));
    assert!(!path_matches("/app/*", "/apps/"));
    assert!(path_matches("*/print", "/invoices/7/print"));
    assert!(path_matches("/a*b*c", "/aXXbYYc"));
    assert!(!path_matches("/a*b*c", "/aXXcYYb"));
    assert!(
        !path_matches("/ab*ba", "/aba"),
        "prefix and suffix may not overlap"
    );
    assert!(path_matches("/login/", "/login/"));
    assert!(!path_matches("/login/", "/login/extra"));
}

#[test]
fn excluded_paths_check_every_pattern() {
    let patterns = vec!["/admin-*".to_owned(), "/login/".to_owned()];
    assert!(path_excluded(&patterns, "/login/"));
    assert!(path_excluded(&patterns, "/admin-mfa/"));
    assert!(!path_excluded(&patterns, "/pricing/"));
    assert!(!path_excluded(&[], "/pricing/"));
}

#[test]
fn patterns_are_validated() {
    assert_eq!(normalize_pattern(" /app/* ").unwrap(), "/app/*");
    assert!(normalize_pattern("*/print").is_ok());
    assert_eq!(normalize_pattern("/café/*").unwrap(), "/caf%C3%A9/*");
    for bad in ["", "app/*", "*", "**", "/a b", "/x?y=1", "/x#top"] {
        assert!(normalize_pattern(bad).is_err(), "{bad:?}");
    }
}
