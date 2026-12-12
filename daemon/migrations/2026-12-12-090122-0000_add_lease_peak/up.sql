-- The most the lease's own job or cgroup held, kept only when that peak is complete.
ALTER TABLE job_runs ADD COLUMN lease_peak_ram_mb BIGINT;
