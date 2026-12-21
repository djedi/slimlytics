-- Configurable, opt-in alert rules and a durable notification queue (#144).
--
-- A rule belongs to one user for one site, so teammates choose their own alerts and a rule (with
-- its state and queued notifications) disappears with the membership that allowed it. Nothing is
-- evaluated until a user creates and enables a rule.
CREATE TABLE alert_rules (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  site_id uuid NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  kind text NOT NULL CHECK (kind IN (
    'trafficSpike','trafficDrop','staleTracking','firstVisitor','firstConversion',
    'revenueMilestone','botSpike','rankingDrop','googleAuthFailure','bingAuthFailure',
    'newReferrer','notFoundSpike')),
  enabled boolean NOT NULL DEFAULT false,
  threshold double precision NOT NULL CHECK (threshold > 0),
  cooldown_minutes integer NOT NULL CHECK (cooldown_minutes BETWEEN 0 AND 10080),
  channel text NOT NULL DEFAULT 'inApp' CHECK (channel IN ('inApp','webhook')),
  webhook_url text CHECK (webhook_url IS NULL OR char_length(webhook_url) BETWEEN 10 AND 2048),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (user_id, site_id, kind),
  CHECK (channel <> 'webhook' OR webhook_url IS NOT NULL),
  -- Keeps (site_id, user_id) pairs tied to a live membership.
  FOREIGN KEY (site_id, user_id) REFERENCES site_memberships(site_id, user_id) ON DELETE CASCADE
);
CREATE INDEX alert_rules_enabled_idx ON alert_rules(site_id) WHERE enabled;

-- The last evaluation of each rule. `episode` counts firings, and names the dedupe key of every
-- notification an episode produces, so re-running an evaluation never queues a duplicate.
CREATE TABLE alert_states (
  rule_id uuid PRIMARY KEY REFERENCES alert_rules(id) ON DELETE CASCADE,
  status text NOT NULL DEFAULT 'ok' CHECK (status IN ('ok','firing')),
  availability text NOT NULL DEFAULT 'available' CHECK (availability IN ('available','unavailable')),
  episode bigint NOT NULL DEFAULT 0,
  subject text,
  last_value double precision,
  last_triggered_at timestamptz,
  last_recovered_at timestamptz,
  last_suppressed_at timestamptz,
  last_evaluated_at timestamptz,
  -- One-shot alerts (first visitor, first conversion, a revenue milestone) remember what fired.
  fired_once text
);

CREATE TABLE alert_notifications (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  enqueue_order bigint GENERATED ALWAYS AS IDENTITY,
  rule_id uuid NOT NULL REFERENCES alert_rules(id) ON DELETE CASCADE,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  site_id uuid NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  kind text NOT NULL,
  transition text NOT NULL CHECK (transition IN ('triggered','recovered')),
  dedupe_key text NOT NULL UNIQUE,
  channel text NOT NULL CHECK (channel IN ('inApp','webhook')),
  payload jsonb NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
  status text NOT NULL DEFAULT 'pending'
    CHECK (status IN ('pending','delivering','delivered','failed','cancelled')),
  attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
  next_attempt_at timestamptz NOT NULL DEFAULT now(),
  locked_until timestamptz,
  last_error text,
  read_at timestamptz,
  delivered_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX alert_notifications_due_idx
  ON alert_notifications(next_attempt_at) WHERE status IN ('pending','delivering');
CREATE INDEX alert_notifications_user_idx ON alert_notifications(user_id, created_at DESC);
CREATE INDEX alert_notifications_rule_idx ON alert_notifications(rule_id);
CREATE INDEX alert_notifications_outstanding_idx ON alert_notifications(rule_id, enqueue_order)
  WHERE status IN ('pending','delivering','failed');
