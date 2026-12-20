-- Extra hosts whose referrals count as internal navigation for a site (its own domain and
-- subdomains always do), such as an app domain or a payment provider's return page. Reports
-- group these referrals as (internal) instead of listing them as outside sources.
ALTER TABLE sites
  ADD COLUMN internal_domains text[] NOT NULL DEFAULT '{}'
    CHECK (cardinality(internal_domains) <= 50);
