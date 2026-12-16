-- A repository the person pinned (ADR 0034): when it was pinned, or NULL.
-- Personal to this installation. Only `set_repository_pinned` writes it: the
-- ordinary insert/update statements leave it alone, so a remote refresh or a
-- discovery pass can never clear a pin.
ALTER TABLE repositories ADD COLUMN pinned_at INTEGER;
