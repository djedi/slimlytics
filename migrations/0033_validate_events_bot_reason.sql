-- Validates the constraint 0032 added NOT VALID. VALIDATE takes a SHARE UPDATE EXCLUSIVE lock,
-- so collection keeps writing while existing rows are checked.
ALTER TABLE events VALIDATE CONSTRAINT events_bot_reason_check;
