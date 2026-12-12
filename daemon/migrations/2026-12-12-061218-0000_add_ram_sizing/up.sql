-- The least RAM a lease may start with, and the RAM a resize changed. NULL where no minimum
-- was named and for resizes that left RAM alone, so older rows need no value.
ALTER TABLE leases ADD COLUMN min_ram_mb BIGINT;
ALTER TABLE lease_resizes ADD COLUMN from_ram_mb BIGINT;
ALTER TABLE lease_resizes ADD COLUMN to_ram_mb BIGINT;
ALTER TABLE lease_resizes ADD COLUMN measured_ram_mb BIGINT;
