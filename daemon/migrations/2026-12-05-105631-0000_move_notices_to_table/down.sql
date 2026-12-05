ALTER TABLE leases ADD COLUMN notified_at_ms BIGINT;

-- Only the delivery of kills and removals had a place before; unleased-load notices are lost.
UPDATE leases
SET notified_at_ms = (
    SELECT delivered_at_ms
    FROM notices
    WHERE notices.lease_id = leases.id AND notices.kind IN ('killed', 'removed')
);

DROP TABLE notices;
