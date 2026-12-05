-- Everything a Claude session must hear about once, each with its own ID: the user's kill or
-- removal of one of its leases, or heavy work it ran with no active lease. Replaces
-- `leases.notified_at_ms`, which could only tell a lease's end. `kind` has no CHECK constraint,
-- so a later kind needs no table rebuild; allotd rejects names it does not know.
-- AUTOINCREMENT so a pruned notice ID is never handed out again.
CREATE TABLE notices (
    id INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
    session_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    -- When the lease ended for a kill or removal, when allotd raised the notice otherwise.
    at_ms BIGINT NOT NULL,
    -- When a hook or tool result told the session; NULL until then.
    delivered_at_ms BIGINT,
    -- The lease a kill or removal ended.
    lease_id BIGINT REFERENCES leases (id) ON DELETE CASCADE,
    -- Unleased load: since when, the average cores, and the busiest process.
    since_ms BIGINT,
    cores FLOAT,
    process_pid BIGINT,
    process_name TEXT,
    process_exe TEXT
);

CREATE INDEX notices_session_id ON notices (session_id);
-- A lease ends once, so it has at most one kill or removal notice.
CREATE UNIQUE INDEX notices_lease_end ON notices (lease_id) WHERE kind IN ('killed', 'removed');

INSERT INTO notices (session_id, kind, at_ms, delivered_at_ms, lease_id)
SELECT session_id, end_cause, ended_at_ms, notified_at_ms, id
FROM leases
WHERE end_cause IN ('killed', 'removed') AND ended_at_ms IS NOT NULL
ORDER BY id;

ALTER TABLE leases DROP COLUMN notified_at_ms;
