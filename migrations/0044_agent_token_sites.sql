-- Agent keys (#151): a key may be limited to an explicit list of sites. NULL keeps the
-- account-wide behaviour every key created before this migration has, so existing keys continue
-- to work unchanged; new keys must choose sites explicitly or opt in to all sites.
ALTER TABLE api_tokens ADD COLUMN site_ids uuid[];
ALTER TABLE api_tokens ADD CONSTRAINT api_tokens_site_ids_valid CHECK (
  site_ids IS NULL OR cardinality(site_ids) BETWEEN 1 AND 200
);

-- REST calls by keys are audited too: 'allowed' when the key passed its scope and site checks,
-- 'denied' when it did not (MCP calls keep 'success' and 'error').
ALTER TABLE agent_audit_log DROP CONSTRAINT agent_audit_log_outcome_check;
ALTER TABLE agent_audit_log ADD CONSTRAINT agent_audit_log_outcome_check
  CHECK (outcome IN ('success','error','allowed','denied'));

-- Per-key activity history is read newest first.
CREATE INDEX agent_audit_token_time_idx ON agent_audit_log(api_token_id, created_at DESC)
  WHERE api_token_id IS NOT NULL;
