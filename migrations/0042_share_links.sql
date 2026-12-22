-- Revocable read-only share links (#147): public stats pages, client links and embedded charts.
-- Only the SHA-256 hash of a link token is stored; the token itself is shown once on creation.
CREATE TABLE share_links (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  site_id uuid NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  created_by uuid REFERENCES users(id) ON DELETE SET NULL,
  kind text NOT NULL CHECK (kind IN ('public', 'client', 'embed')),
  label text NOT NULL CHECK (char_length(label) BETWEEN 1 AND 80),
  token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
  token_hint text NOT NULL,
  -- Allowlisted metric names (validated in backend/src/shares.rs).
  metrics text[] NOT NULL CHECK (cardinality(metrics) >= 1),
  range_days integer NOT NULL CHECK (range_days BETWEEN 1 AND 365),
  -- Argon2 hash; NULL means no password.
  password_hash text,
  expires_at timestamptz,
  attribution boolean NOT NULL DEFAULT true,
  revoked_at timestamptz,
  last_viewed_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX share_links_site_idx ON share_links (site_id, created_at DESC);
