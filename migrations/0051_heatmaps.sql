-- Opt-in aggregate heatmaps (#163). Exact public paths whose sampled click and scroll bins are
-- kept; empty means off.
ALTER TABLE sites ADD COLUMN heatmap_paths text[] NOT NULL DEFAULT '{}';

-- Counters only: `views` is how many sampled page views touched a bin that day. There is no
-- visitor, session, event, element or time of day, so rows cannot be traced to a visit.
CREATE TABLE heatmap_bins (
  site_id uuid NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  day date NOT NULL,
  path text NOT NULL,
  viewport text NOT NULL CHECK (viewport IN ('mobile','tablet','desktop','wide')),
  -- click: grid cell (row * 10 + column). scroll: deepest row seen, once per view.
  kind text NOT NULL CHECK (kind IN ('click','scroll')),
  bin smallint NOT NULL CHECK (bin >= 0 AND bin < CASE kind WHEN 'click' THEN 200 ELSE 20 END),
  views bigint NOT NULL CHECK (views > 0),
  PRIMARY KEY (site_id,path,viewport,day,kind,bin)
);
CREATE INDEX heatmap_bins_day_idx ON heatmap_bins(day);
