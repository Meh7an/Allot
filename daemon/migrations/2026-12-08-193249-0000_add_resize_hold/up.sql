-- How the answers to a resize hold a running lease: `held` (no more resizing in this run) or
-- `pinned` (its job's size is pinned: never lowered, grown back up to the pin). NULL while
-- allotd resizes it freely. No CHECK constraint, so a later hold needs no table rebuild.
ALTER TABLE leases ADD COLUMN resize_hold TEXT;
