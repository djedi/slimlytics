//! Per-site path exclusion: pages whose events a site never wants collected, such as an admin
//! area or a signed-in app served from the marketing domain.

/// At most this many patterns per site.
pub const MAX_EXCLUDED_PATHS: usize = 50;

/// Validates and normalizes one exclusion pattern: a path starting with `/` in which `*`
/// matches any run of characters (`/admin-*`, `/app/*`, `*/print`). Returns the pattern or
/// why it is invalid.
pub fn normalize_pattern(value: &str) -> Result<String, &'static str> {
    let value = value.trim();
    if value.is_empty() || value.len() > 512 {
        return Err("path patterns are 1 to 512 characters");
    }
    if !(value.starts_with('/') || value.starts_with('*')) {
        return Err("path patterns start with / (or * to match any prefix)");
    }
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) || value.contains(['?', '#']) {
        return Err("path patterns match the path only: no spaces, query or fragment");
    }
    if value.trim_matches('*').is_empty() {
        return Err("a pattern of only * would exclude every page");
    }
    // Stored event paths are percent-encoded as browsers send them, so encode the pattern's
    // other characters the same way (/café/ matches /caf%C3%A9/).
    let mut encoded = String::with_capacity(value.len());
    for c in value.chars() {
        if c.is_ascii() {
            encoded.push(c);
        } else {
            let mut buffer = [0; 4];
            for byte in c.encode_utf8(&mut buffer).bytes() {
                encoded.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    Ok(encoded)
}

/// Whether `path` matches `pattern`, where `*` matches any run of characters (including
/// none) and everything else matches literally. The whole path must match.
pub fn path_matches(pattern: &str, path: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == path;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !path.starts_with(first) || path.len() < first.len() + last.len() {
        return false;
    }
    let mut rest = &path[first.len()..];
    for middle in &parts[1..parts.len() - 1] {
        match rest.find(middle) {
            Some(index) => rest = &rest[index + middle.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// Whether any of `patterns` excludes `path`.
pub fn path_excluded(patterns: &[String], path: &str) -> bool {
    patterns.iter().any(|pattern| path_matches(pattern, path))
}
