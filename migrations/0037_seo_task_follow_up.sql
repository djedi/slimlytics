-- Keep the first complete observation: search-metric retention may prune it later.
ALTER TABLE seo_tasks ADD COLUMN measured_follow_up jsonb;