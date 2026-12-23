-- White-label reporting for client portfolios (#161).
--
-- One brand per portfolio. Composite foreign keys carry the owning user, so the database itself
-- refuses to pair one user's report with another user's branding.
ALTER TABLE portfolios ADD CONSTRAINT portfolios_id_user_key UNIQUE (id, user_id);

CREATE TABLE portfolio_brands (
  portfolio_id uuid PRIMARY KEY,
  user_id uuid NOT NULL,
  revision uuid NOT NULL DEFAULT gen_random_uuid(),
  display_name text NOT NULL CHECK (char_length(display_name) BETWEEN 1 AND 60),
  accent_color text CHECK (accent_color ~ '^#[0-9a-f]{6}$'),
  footer text NOT NULL DEFAULT '' CHECK (char_length(footer) <= 160),
  attribution boolean NOT NULL DEFAULT true,
  -- Client-safe templates, defined in backend/src/branding.rs.
  template text NOT NULL DEFAULT 'overview' CHECK (template IN ('overview','acquisition','full')),
  -- Validated and rebuilt without metadata before storage.
  logo_type text CHECK (logo_type IN ('image/png','image/jpeg')),
  logo bytea CHECK (octet_length(logo) <= 131072),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  CHECK ((logo IS NULL) = (logo_type IS NULL)),
  UNIQUE (portfolio_id, user_id),
  FOREIGN KEY (portfolio_id, user_id) REFERENCES portfolios(id, user_id) ON DELETE CASCADE
);

-- A branded share link. Removing the branding leaves the link working, unbranded.
ALTER TABLE share_links
  ADD COLUMN portfolio_id uuid REFERENCES portfolio_brands(portfolio_id) ON DELETE SET NULL;
ALTER TABLE share_links ADD CONSTRAINT share_links_badge_no_brand
  CHECK (kind <> 'badge' OR portfolio_id IS NULL);
CREATE INDEX share_links_portfolio_idx ON share_links (portfolio_id) WHERE portfolio_id IS NOT NULL;

-- A branded report about one portfolio, beside the account's own report (portfolio_id NULL).
ALTER TABLE briefing_subscriptions ADD COLUMN portfolio_id uuid;
ALTER TABLE briefing_subscriptions ADD CONSTRAINT briefing_subscriptions_portfolio_fkey
  FOREIGN KEY (portfolio_id, user_id) REFERENCES portfolio_brands(portfolio_id, user_id)
  ON DELETE CASCADE;
ALTER TABLE briefing_subscriptions DROP CONSTRAINT briefing_subscriptions_user_id_cadence_key;
ALTER TABLE briefing_subscriptions ADD CONSTRAINT briefing_subscriptions_scope_key
  UNIQUE NULLS NOT DISTINCT (user_id, cadence, portfolio_id);

-- The branding is snapshotted with the queued email, and cleared with its body.
ALTER TABLE briefing_deliveries
  ADD COLUMN brand_revision uuid,
  ADD COLUMN brand_name text,
  ADD COLUMN body_html text CHECK (char_length(body_html) <= 100000),
  ADD COLUMN logo_type text,
  ADD COLUMN logo bytea;
