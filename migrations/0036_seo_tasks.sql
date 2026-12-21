-- SEO findings turned into tasks. One row per recurring finding (engine, kind and normalised
-- subject), so a finding seen again in a later period updates its task instead of adding one.
CREATE TABLE seo_tasks (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  site_id uuid NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  source text NOT NULL CHECK (source IN ('google', 'bing')),
  kind text NOT NULL CHECK (kind IN ('quickWin', 'risingQuery', 'decayingPage', 'inactivePage',
                                     'competingPages', 'weakLanding')),
  dedupe_key text NOT NULL,
  subject text NOT NULL,
  status text NOT NULL DEFAULT 'open'
    CHECK (status IN ('open', 'snoozed', 'dismissed', 'completed')),
  snoozed_until date,
  potential_clicks double precision NOT NULL DEFAULT 0 CHECK (potential_clicks >= 0),
  recommended_action text NOT NULL,
  supporting_queries text[] NOT NULL DEFAULT '{}',
  supporting_pages text[] NOT NULL DEFAULT '{}',
  -- The finding as last reported (aggregate search metrics only).
  evidence jsonb NOT NULL DEFAULT '{}',
  -- Number of distinct report periods (by end date) the finding was detected in.
  occurrences integer NOT NULL DEFAULT 1,
  first_period_to date NOT NULL,
  last_period_from date NOT NULL,
  last_period_to date NOT NULL,
  completed_at timestamptz,
  -- Subject metrics for the window before completion, kept so the follow-up survives row pruning.
  baseline jsonb,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (site_id, dedupe_key)
);
CREATE INDEX seo_tasks_site_status_idx ON seo_tasks(site_id, status, potential_clicks DESC);

CREATE TABLE seo_task_events (
  id bigserial PRIMARY KEY,
  task_id uuid NOT NULL REFERENCES seo_tasks(id) ON DELETE CASCADE,
  action text NOT NULL CHECK (action IN ('created', 'detected', 'recurred', 'snoozed',
                                         'dismissed', 'completed', 'reopened')),
  -- NULL for detections and for actors whose account was deleted.
  actor_id uuid REFERENCES users(id) ON DELETE SET NULL,
  note text CHECK (note IS NULL OR char_length(note) <= 500),
  period_from date,
  period_to date,
  potential_clicks double precision,
  created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX seo_task_events_task_idx ON seo_task_events(task_id, id);

-- Derived data must not survive disconnects or follow another property.
CREATE FUNCTION clear_seo_tasks() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  DELETE FROM seo_tasks WHERE site_id = OLD.site_id AND source = TG_ARGV[0];
  RETURN OLD;
END;
$$;
CREATE TRIGGER clear_google_tasks AFTER DELETE ON search_console_integrations
  FOR EACH ROW EXECUTE FUNCTION clear_seo_tasks('google');
CREATE TRIGGER reset_google_tasks AFTER UPDATE ON search_console_integrations
  FOR EACH ROW WHEN (OLD.property_url IS DISTINCT FROM NEW.property_url OR OLD.connected_by IS DISTINCT FROM NEW.connected_by)
  EXECUTE FUNCTION clear_seo_tasks('google');
CREATE TRIGGER clear_bing_tasks AFTER DELETE ON bing_webmaster_integrations
  FOR EACH ROW EXECUTE FUNCTION clear_seo_tasks('bing');
CREATE TRIGGER reset_bing_tasks AFTER UPDATE ON bing_webmaster_integrations
  FOR EACH ROW WHEN (OLD.site_url IS DISTINCT FROM NEW.site_url OR OLD.connection_id IS DISTINCT FROM NEW.connection_id)
  EXECUTE FUNCTION clear_seo_tasks('bing');
