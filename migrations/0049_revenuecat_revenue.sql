-- Opt-in RevenueCat adapter for revenue attribution. Slimlytics only receives webhooks
-- authenticated with an Authorization header value the owner chooses; no RevenueCat API key is
-- stored, so it cannot change subscriptions, grant entitlements or charge customers.

ALTER TABLE revenue_pending_refunds DROP CONSTRAINT revenue_pending_refunds_provider_check;
ALTER TABLE revenue_pending_refunds ADD CONSTRAINT revenue_pending_refunds_provider_check
  CHECK (provider IN ('stripe', 'paddle', 'lemonsqueezy', 'revenuecat'));

CREATE TABLE revenuecat_connections (
  site_id uuid PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
  -- Unguessable webhook path token; stable while connected, new after a disconnect.
  id uuid NOT NULL UNIQUE DEFAULT gen_random_uuid(),
  -- The webhook Authorization header value, encrypted with a key derived from the identity
  -- secret. NULL until the owner pastes it; every webhook is refused until then.
  secret_sealed text,
  live_mode boolean NOT NULL DEFAULT false,
  created_at timestamptz NOT NULL DEFAULT now(),
  last_event_at timestamptz,
  last_event_type text,
  last_status text,
  last_error text
);
