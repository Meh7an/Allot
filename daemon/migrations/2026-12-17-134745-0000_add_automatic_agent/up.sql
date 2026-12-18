-- The subagent whose tool call an automatic lease is for, so the end of one agent's turn ends
-- no other's lease. NULL for a call of the session's own turn and for a lease that is not automatic.
ALTER TABLE leases ADD COLUMN auto_agent_id TEXT;
