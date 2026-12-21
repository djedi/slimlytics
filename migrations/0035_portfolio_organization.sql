-- Per-user organization of the All sites portfolio: pinned sites and named groups.
-- Both reference site_memberships, so losing access to a site (membership removed or
-- site deleted) drops it from that user's pins and groups without touching anyone else's.
CREATE TABLE site_favorites (
  user_id uuid NOT NULL,
  site_id uuid NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (user_id, site_id),
  FOREIGN KEY (site_id, user_id) REFERENCES site_memberships(site_id, user_id) ON DELETE CASCADE
);

CREATE TABLE portfolios (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
  created_at timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX portfolios_user_name_idx ON portfolios(user_id, lower(name));

CREATE TABLE portfolio_sites (
  portfolio_id uuid NOT NULL REFERENCES portfolios(id) ON DELETE CASCADE,
  user_id uuid NOT NULL,
  site_id uuid NOT NULL,
  PRIMARY KEY (portfolio_id, site_id),
  FOREIGN KEY (site_id, user_id) REFERENCES site_memberships(site_id, user_id) ON DELETE CASCADE
);
CREATE INDEX portfolio_sites_member_idx ON portfolio_sites(site_id, user_id);
