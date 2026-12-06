-- Older allotd builds reject notice kinds they do not know, so resized notices go with the
-- resizes. The leases keep the size of their newest resize.
DELETE FROM notices WHERE kind = 'resized';

ALTER TABLE notices DROP COLUMN resize_id;

DROP TABLE lease_resizes;
