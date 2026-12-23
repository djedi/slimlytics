-- Opt-in Paddle Billing adapter for revenue attribution. Slimlytics only receives signed
-- notifications; no Paddle API key is stored, so it cannot change subscriptions or charge
-- customers.

-- Held refunds are shared by all provider adapters. Keys are provider-prefixed
-- ("stripe:…", "paddle:…"), so the existing primary key stays unique.
ALTER TABLE stripe_pending_refunds RENAME TO revenue_pending_refunds;
ALTER INDEX stripe_pending_refunds_sale_idx RENAME TO revenue_pending_refunds_sale_idx;
ALTER TABLE revenue_pending_refunds
  ADD COLUMN provider text NOT NULL DEFAULT 'stripe' CHECK (provider IN ('stripe', 'paddle'));
-- Older workers still use this name during rolling upgrades. Keep their inserts
-- defaulting to Stripe and their site-wide deletes scoped to Stripe only.
CREATE VIEW stripe_pending_refunds AS
    SELECT site_id, idempotency_key, refund_of, amount, currency, occurred_at
    FROM revenue_pending_refunds WHERE provider = 'stripe' WITH CHECK OPTION;

CREATE TABLE paddle_connections (
  site_id uuid PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
  -- Unguessable notification path token; stable while connected, new after a disconnect.
  id uuid NOT NULL UNIQUE DEFAULT gen_random_uuid(),
  -- The destination's secret key, encrypted with a key derived from the identity secret.
  -- NULL until the owner pastes it; every notification is refused until then.
  secret_sealed text,
  live_mode boolean NOT NULL DEFAULT false,
  created_at timestamptz NOT NULL DEFAULT now(),
  last_event_at timestamptz,
  last_event_type text,
  last_status text,
  last_error text
);
