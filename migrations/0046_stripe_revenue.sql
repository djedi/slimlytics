-- Opt-in Stripe adapter for revenue attribution. Slimlytics only receives signed webhooks;
-- no Stripe API key is stored, so it cannot change subscriptions or charge customers.
ALTER TABLE revenue_conversions ADD COLUMN sandbox boolean NOT NULL DEFAULT false;

CREATE TABLE stripe_connections (
  site_id uuid PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
  -- Unguessable webhook path token; stable while connected, new after a disconnect.
  id uuid NOT NULL UNIQUE DEFAULT gen_random_uuid(),
  -- The endpoint signing secret, encrypted with a key derived from the identity secret.
  -- NULL until the owner pastes it; every event is refused until then.
  secret_sealed text,
  live_mode boolean NOT NULL DEFAULT false,
  created_at timestamptz NOT NULL DEFAULT now(),
  last_event_at timestamptz,
  last_event_type text,
  last_status text,
  last_error text
);

-- Refunds that arrived before their sale. Applied when the sale is recorded; removed with
-- the connection or the site.
CREATE TABLE stripe_pending_refunds (
  site_id uuid NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  idempotency_key text NOT NULL,
  refund_of text NOT NULL,
  amount double precision NOT NULL,
  currency text NOT NULL,
  occurred_at timestamptz NOT NULL,
  received_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (site_id, idempotency_key)
);
CREATE INDEX stripe_pending_refunds_sale_idx ON stripe_pending_refunds(site_id, refund_of);
