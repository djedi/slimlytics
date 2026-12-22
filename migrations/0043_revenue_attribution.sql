-- Opt-in first-party revenue attribution and server-confirmed conversions/refunds.
ALTER TABLE sites ADD COLUMN revenue_attribution boolean NOT NULL DEFAULT false;

CREATE TABLE revenue_conversions (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  site_id uuid NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  idempotency_key text NOT NULL CHECK (char_length(idempotency_key) BETWEEN 8 AND 128),
  kind text NOT NULL CHECK (kind IN ('conversion', 'refund')),
  event_name text NOT NULL CHECK (char_length(event_name) BETWEEN 1 AND 64),
  amount numeric(18,4) NOT NULL CHECK (amount >= 0),
  currency char(3) NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
  occurred_at timestamptz NOT NULL,
  -- Site-keyed HMAC of the caller's customer ID; never the raw value.
  customer_hash text,
  -- Rotating site-keyed visitor ID the conversion was joined to, when attribution is on.
  visitor_id text,
  channel text NOT NULL DEFAULT 'unknown'
    CHECK (channel IN ('ai', 'search', 'direct', 'other', 'unknown')),
  refund_of uuid REFERENCES revenue_conversions(id) ON DELETE CASCADE,
  CHECK ((kind = 'refund') = (refund_of IS NOT NULL)),
  -- Fingerprint of the accepted payload, so a reused key with a different payload conflicts.
  payload_hash text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (site_id, idempotency_key)
);
CREATE INDEX revenue_conversions_site_time_idx ON revenue_conversions(site_id, occurred_at DESC);
CREATE INDEX revenue_conversions_refund_idx ON revenue_conversions(refund_of) WHERE refund_of IS NOT NULL;
