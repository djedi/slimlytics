-- Why a heuristic reclassified an event as automated. NULL for events classified by a known
-- crawler name, published crawler network, or user-agent marker, and for every human event.
-- Heuristic detections set traffic_class='bot' together with a reason, so every existing
-- traffic_class='human' filter keeps working, and a rule can be reviewed or reversed with
-- WHERE bot_reason = '<code>'. Adding a nullable column without a default is metadata-only.
ALTER TABLE events
  ADD COLUMN bot_reason text,
  ADD CONSTRAINT events_bot_reason_check
    CHECK (bot_reason IS NULL OR (traffic_class = 'bot' AND bot_reason IN ('rapid', 'unparseable-ua', 'webdriver')));

-- Browser events whose user agent named neither a browser nor an operating system. A page
-- running the tracker always comes from a browser, so these are scripted clients.
UPDATE events
SET traffic_class = 'bot', bot_reason = 'unparseable-ua'
WHERE traffic_class = 'human'
  AND ingestion_source = 'browser'
  AND browser = 'Other'
  AND os = 'Other';
