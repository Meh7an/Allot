ALTER TABLE leases ADD COLUMN bind_tool_use_id TEXT;
ALTER TABLE leases ADD COLUMN bound_at_ms BIGINT;
ALTER TABLE leases ADD COLUMN bound_pid BIGINT;
ALTER TABLE leases ADD COLUMN bound_pid_start_time BIGINT;

-- The single binding of before keeps each lease's newest report.
UPDATE leases
SET (bind_tool_use_id, bound_at_ms, bound_pid, bound_pid_start_time) = (
    SELECT tool_use_id, bound_at_ms, root_pid, root_start_time
    FROM lease_bindings
    WHERE lease_bindings.lease_id = leases.id
    ORDER BY bound_at_ms DESC, tool_use_id DESC
    LIMIT 1
);

DROP TABLE lease_bindings;
