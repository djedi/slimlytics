-- Browser traffic from cloud and hosting networks is likely automated (scrapers, form bots):
-- classified as bot_reason 'datacenter' when an ASN database is configured, kept apart from
-- people and from declared crawlers. NOT VALID makes the swap instant; 0033 validates
-- existing rows in its own transaction, which does not block writes.
ALTER TABLE events DROP CONSTRAINT events_bot_reason_check;
ALTER TABLE events
  ADD CONSTRAINT events_bot_reason_check
    CHECK (bot_reason IS NULL OR (traffic_class = 'bot'
      AND bot_reason IN ('rapid', 'unparseable-ua', 'webdriver', 'datacenter'))) NOT VALID;
