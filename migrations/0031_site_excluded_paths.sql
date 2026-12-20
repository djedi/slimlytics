-- Path patterns whose events a site never collects (`*` matches any characters), such as an
-- admin area or a signed-in app served from the marketing domain. Collection drops matching
-- events before storing them.
ALTER TABLE sites
  ADD COLUMN excluded_paths text[] NOT NULL DEFAULT '{}'
    CHECK (cardinality(excluded_paths) <= 50);
