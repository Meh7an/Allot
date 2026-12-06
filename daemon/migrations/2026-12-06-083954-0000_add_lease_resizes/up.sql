-- Every time allotd resized a running lease: from and to how many cores, when, why, and the
-- average use that decided it. `cause` has no CHECK constraint, so a later cause needs no table
-- rebuild; allotd rejects names it does not know.
CREATE TABLE lease_resizes (
    id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
    lease_id BIGINT NOT NULL REFERENCES leases (id) ON DELETE CASCADE,
    at_ms BIGINT NOT NULL,
    from_cores FLOAT NOT NULL,
    to_cores FLOAT NOT NULL,
    cause TEXT NOT NULL,
    -- NULL when no measurement decided the resize.
    measured_cores FLOAT
);

CREATE INDEX lease_resizes_lease_id ON lease_resizes (lease_id);

-- The resize a `resized` notice tells; NULL for the other kinds.
ALTER TABLE notices ADD COLUMN resize_id BIGINT REFERENCES lease_resizes (id) ON DELETE CASCADE;
