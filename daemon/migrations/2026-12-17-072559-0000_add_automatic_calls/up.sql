-- The tool call an automatic lease is for, and the background task that call left running once
-- its end reported one. NULL for a lease a session asked for itself, and for older leases.
ALTER TABLE leases ADD COLUMN auto_tool_use_id TEXT;
ALTER TABLE leases ADD COLUMN auto_task_id TEXT;
