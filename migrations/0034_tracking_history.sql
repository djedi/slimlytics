-- Retention increases cannot restore deleted events. Preserve the latest
-- possible cleanup cutoff, including changes made by older application builds.
ALTER TABLE sites ADD COLUMN tracking_history_start timestamptz;

-- Before this migration no retention history was recorded. The shortest
-- permitted retention was one day; edits might have extended it.
UPDATE sites SET tracking_history_start = updated_at - interval '1 day'
WHERE updated_at > created_at + interval '1 day';

CREATE FUNCTION remember_tracking_history_start() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.tracking_history_start := GREATEST(OLD.tracking_history_start,
        clock_timestamp() - make_interval(days => OLD.retention_days));
    RETURN NEW;
END;
$$;

CREATE TRIGGER sites_retention_increased BEFORE UPDATE OF retention_days ON sites
FOR EACH ROW WHEN (NEW.retention_days > OLD.retention_days)
EXECUTE FUNCTION remember_tracking_history_start();
