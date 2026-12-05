-- Whether `allot guard` reported the command rather than the PreToolUse hook. Its row is keyed
-- by the guard process instead of a tool call, and its root is that process from the start.
ALTER TABLE lease_bindings ADD COLUMN guard BOOLEAN NOT NULL DEFAULT FALSE;
