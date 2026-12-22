-- Alert destinations: Slack, Discord, Telegram and signed generic webhooks (#146).
--
-- A destination belongs to one user and receives that user's alert notifications that match its
-- filters. The credential (webhook URL or Telegram bot token) is AES-GCM encrypted by the backend
-- and erased when the destination is revoked.
CREATE TABLE alert_destinations (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  kind text NOT NULL CHECK (kind IN ('slack','discord','telegram','webhook')),
  name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
  -- A display hint with no secret material, e.g. "hooks.slack.com".
  target_hint text NOT NULL CHECK (char_length(target_hint) <= 200),
  secret_ciphertext text CHECK (secret_ciphertext IS NULL OR char_length(secret_ciphertext) <= 8192),
  status text NOT NULL DEFAULT 'active' CHECK (status IN ('active','disabled','revoked')),
  -- Empty arrays mean "all sites" / "all alert kinds".
  site_ids uuid[] NOT NULL DEFAULT '{}' CHECK (cardinality(site_ids) <= 200),
  kinds text[] NOT NULL DEFAULT '{}' CHECK (cardinality(kinds) <= 50),
  transitions text[] NOT NULL DEFAULT '{triggered,recovered}'
    CHECK (cardinality(transitions) BETWEEN 1 AND 2
      AND transitions <@ ARRAY['triggered','recovered']::text[]),
  -- Only notifications created since the destination was (re-)enabled are forwarded.
  active_since timestamptz NOT NULL DEFAULT now(),
  signing_version integer NOT NULL DEFAULT 1 CHECK (signing_version > 0),
  consecutive_failures integer NOT NULL DEFAULT 0 CHECK (consecutive_failures >= 0),
  last_delivered_at timestamptz,
  last_error text CHECK (last_error IS NULL OR char_length(last_error) <= 500),
  revoked_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  CHECK ((status = 'revoked') = (secret_ciphertext IS NULL))
);
CREATE INDEX alert_destinations_user_idx ON alert_destinations(user_id, created_at);
CREATE INDEX alert_destinations_active_idx ON alert_destinations(user_id) WHERE status = 'active';

CREATE TABLE alert_destination_deliveries (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  enqueue_order bigint GENERATED ALWAYS AS IDENTITY,
  destination_id uuid NOT NULL REFERENCES alert_destinations(id) ON DELETE CASCADE,
  -- NULL for test deliveries.
  notification_id uuid REFERENCES alert_notifications(id) ON DELETE CASCADE,
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  is_test boolean NOT NULL DEFAULT false,
  payload jsonb NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
  status text NOT NULL DEFAULT 'pending'
    CHECK (status IN ('pending','delivering','delivered','failed','cancelled')),
  attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
  next_attempt_at timestamptz NOT NULL DEFAULT now(),
  locked_until timestamptz,
  last_error text CHECK (last_error IS NULL OR char_length(last_error) <= 500),
  delivered_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (destination_id, notification_id),
  CHECK (is_test = (notification_id IS NULL))
);
CREATE INDEX alert_destination_deliveries_due_idx
  ON alert_destination_deliveries(next_attempt_at) WHERE status IN ('pending','delivering');
CREATE INDEX alert_destination_deliveries_destination_idx
  ON alert_destination_deliveries(destination_id, enqueue_order);
-- At most one outstanding test per destination.
CREATE UNIQUE INDEX alert_destination_deliveries_one_test_idx
  ON alert_destination_deliveries(destination_id) WHERE is_test AND status IN ('pending','delivering');
