-- no-transaction
-- Lets the dashboard count heuristically excluded events by reason for a site and range
-- without scanning its human traffic. Heuristic bots are a small share of events, so the
-- partial index stays small. Built concurrently so collection keeps writing during the build.
CREATE INDEX CONCURRENTLY IF NOT EXISTS events_site_bot_reason_time_idx
  ON events(site_id, occurred_at) INCLUDE (bot_reason)
  WHERE bot_reason IS NOT NULL;
