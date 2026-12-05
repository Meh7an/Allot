DELETE FROM lease_bindings WHERE guard;
ALTER TABLE lease_bindings DROP COLUMN guard;
