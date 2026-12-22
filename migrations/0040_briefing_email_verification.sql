-- Confirm that a briefing recipient currently controls the account email before any report is enabled.
CREATE TABLE briefing_email_verifications (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  email text NOT NULL,
  code_hash text NOT NULL CHECK (char_length(code_hash) = 64),
  requested_at timestamptz NOT NULL DEFAULT now(),
  expires_at timestamptz NOT NULL,
  attempts smallint NOT NULL DEFAULT 0 CHECK (attempts >= 0 AND attempts <= 5),
  verified_at timestamptz
);
CREATE INDEX briefing_email_verifications_user_requested_idx
  ON briefing_email_verifications(user_id, requested_at DESC);
CREATE UNIQUE INDEX briefing_email_verifications_active_email_idx
  ON briefing_email_verifications(user_id, email) WHERE verified_at IS NOT NULL;
