-- The RAM a request asked for, kept beside `ram_mb`, which from now on is what the lease
-- reserves and is below `asked_ram_mb` once a grant shrinks to fit. NULL for older leases.
ALTER TABLE leases ADD COLUMN asked_ram_mb BIGINT;
-- Whether the run started with less RAM than it asked for. Estimates leave such a run out: its
-- command was narrowed to fit, so it shows less than the job needs.
ALTER TABLE job_runs ADD COLUMN ram_shrunk BOOLEAN NOT NULL DEFAULT FALSE;
