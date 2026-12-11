-- Drop unused indexes on events to cut INSERT write amplification, WAL volume, and disk usage.
-- None of these indexes are used by any WHERE predicate in reporting or maintenance queries:
--   - events_properties_gin_idx: no JSONB containment/key operators (@>, ?, ->) exist in the codebase.
--   - events_site_region_time_idx / city / campaign / content / session: dimension reports filter
--     by (site_id, occurred_at) and GROUP BY those columns, so composite B-trees with the dimension
--     as the second key cannot satisfy time-range scans.
DROP INDEX IF EXISTS events_properties_gin_idx;
DROP INDEX IF EXISTS events_site_region_time_idx;
DROP INDEX IF EXISTS events_site_city_time_idx;
DROP INDEX IF EXISTS events_site_campaign_time_idx;
DROP INDEX IF EXISTS events_site_content_time_idx;
DROP INDEX IF EXISTS events_site_session_idx;
