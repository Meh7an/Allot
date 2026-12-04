-- Every command the PreToolUse hook reported under a lease, one row per tool call, replacing the
-- lease's single binding: a lease keeps each command that may still run under it. Processes that
-- started before `bound_at_ms` are never part of the command.
CREATE TABLE lease_bindings (
    lease_id BIGINT NOT NULL REFERENCES leases (id) ON DELETE CASCADE,
    tool_use_id TEXT NOT NULL,
    bound_at_ms BIGINT NOT NULL,
    -- Root of the command's process tree, once it is found.
    root_pid BIGINT,
    root_start_time BIGINT,
    PRIMARY KEY (lease_id, tool_use_id)
);

INSERT INTO lease_bindings (lease_id, tool_use_id, bound_at_ms, root_pid, root_start_time)
SELECT id, bind_tool_use_id, bound_at_ms, bound_pid, bound_pid_start_time
FROM leases
WHERE bind_tool_use_id IS NOT NULL AND bound_at_ms IS NOT NULL;

ALTER TABLE leases DROP COLUMN bound_pid_start_time;
ALTER TABLE leases DROP COLUMN bound_pid;
ALTER TABLE leases DROP COLUMN bound_at_ms;
ALTER TABLE leases DROP COLUMN bind_tool_use_id;
