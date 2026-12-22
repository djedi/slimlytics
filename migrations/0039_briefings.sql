-- Opt-in daily briefings and weekly email reports (#145).
--
-- One row per user and cadence. Nothing is sent until the user enables it. The schedule is a
-- local hour (and weekday for weekly reports) in the user's chosen IANA time zone; next_run_at
-- is recomputed after every run so daylight-saving changes keep the wall-clock time.
CREATE TABLE briefing_subscriptions (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  cadence text NOT NULL CHECK (cadence IN ('daily','weekly')),
  enabled boolean NOT NULL DEFAULT false,
  timezone text NOT NULL DEFAULT 'UTC' CHECK (char_length(timezone) BETWEEN 1 AND 64),
  send_hour smallint NOT NULL DEFAULT 8 CHECK (send_hour BETWEEN 0 AND 23),
  -- ISO weekday, 1 = Monday; only used by weekly reports.
  weekday smallint NOT NULL DEFAULT 1 CHECK (weekday BETWEEN 1 AND 7),
  -- Optional AI summary of aggregate figures; off unless the user opts in.
  ai_summary boolean NOT NULL DEFAULT false,
  next_run_at timestamptz,
  last_sent_at timestamptz,
  -- Preference edits change updated_at, but only re-enabling starts new coverage.
  coverage_started_at timestamptz NOT NULL DEFAULT now(),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (user_id, cadence)
);
CREATE INDEX briefing_subscriptions_due_idx ON briefing_subscriptions(next_run_at) WHERE enabled;

-- A durable outbox. The email is rendered once per subscription and period (period_key), so
-- overlapping workers, restarts and the DST "repeated hour" cannot queue a period twice, and
-- retries resend exactly the same content.
CREATE TABLE briefing_deliveries (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  subscription_id uuid NOT NULL REFERENCES briefing_subscriptions(id) ON DELETE CASCADE,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  period_key text NOT NULL,
  subject text NOT NULL CHECK (char_length(subject) <= 300),
  site_ids uuid[] NOT NULL,
  body text NOT NULL CHECK (char_length(body) <= 100000),
  ai_summary boolean NOT NULL DEFAULT false,
  status text NOT NULL DEFAULT 'pending'
    CHECK (status IN ('pending','delivering','delivered','failed','cancelled')),
  attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
  next_attempt_at timestamptz NOT NULL DEFAULT now(),
  locked_until timestamptz,
  last_error text,
  delivered_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (subscription_id, period_key)
);
CREATE INDEX briefing_deliveries_due_idx
  ON briefing_deliveries(next_attempt_at) WHERE status IN ('pending','delivering');
CREATE INDEX briefing_deliveries_user_idx ON briefing_deliveries(user_id, created_at DESC);
