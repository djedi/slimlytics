-- Embeddable traffic milestone badges (#160): a `badge` kind of share link (#147).
-- `badge_precision` is 'milestone' (only the highest threshold reached, e.g. "10K+") unless the
-- owner explicitly opts in to 'exact'. It is ignored for other link kinds.
ALTER TABLE share_links DROP CONSTRAINT share_links_kind_check;
ALTER TABLE share_links ADD CONSTRAINT share_links_kind_check
  CHECK (kind IN ('public', 'client', 'embed', 'badge'));
ALTER TABLE share_links ADD COLUMN badge_precision text NOT NULL DEFAULT 'milestone'
  CHECK (badge_precision IN ('milestone', 'exact'));
-- Badges are images and can never carry a password.
ALTER TABLE share_links ADD CONSTRAINT share_links_badge_no_password
  CHECK (kind <> 'badge' OR password_hash IS NULL);
