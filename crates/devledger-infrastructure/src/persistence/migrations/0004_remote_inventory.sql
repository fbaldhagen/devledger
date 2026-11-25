-- Phase 4: remote repository inventory.
--
-- Provider-reported metadata is a *cache*: it is replaced by every successful
-- synchronisation and left alone by a failed one. Git state is still never
-- stored.

-- What the provider said about a repository (all NULL until synchronised).
-- `remote_description` is the provider's text; `repositories.description`
-- remains the person's own and is never overwritten by a synchronisation.
ALTER TABLE repositories ADD COLUMN remote_description TEXT;
ALTER TABLE repositories ADD COLUMN remote_language TEXT;
ALTER TABLE repositories ADD COLUMN remote_is_fork INTEGER
    CHECK (remote_is_fork IN (0, 1));
ALTER TABLE repositories ADD COLUMN remote_is_archived INTEGER
    CHECK (remote_is_archived IN (0, 1));
ALTER TABLE repositories ADD COLUMN remote_pushed_at INTEGER;
ALTER TABLE repositories ADD COLUMN remote_owner_kind TEXT
    CHECK (remote_owner_kind IN ('user', 'organization'));
ALTER TABLE repositories ADD COLUMN remote_owner_id INTEGER;

-- One cached page of a provider's repository listing. The address is the
-- cache key and `etag` the validator for conditional requests. Rows are
-- replaced wholesale by each listing, in order of `position`.
CREATE TABLE remote_listing_pages (
    provider     TEXT    NOT NULL CHECK (provider IN ('github')),
    position     INTEGER NOT NULL CHECK (position >= 0),
    url          TEXT    NOT NULL,
    etag         TEXT,
    next_url     TEXT,
    skipped      INTEGER NOT NULL CHECK (skipped >= 0),
    repositories TEXT    NOT NULL,
    PRIMARY KEY (provider, position),
    UNIQUE (provider, url)
) STRICT;

-- How the last attempts to synchronise a provider went (one row each).
CREATE TABLE remote_sync_state (
    provider           TEXT    NOT NULL PRIMARY KEY CHECK (provider IN ('github')),
    account_id         INTEGER,
    last_attempt_at    INTEGER,
    last_success_at    INTEGER,
    last_complete_at   INTEGER,
    outcome            TEXT    NOT NULL
        CHECK (outcome IN ('never', 'complete', 'partial', 'truncated', 'failed')),
    failure            TEXT,
    retry_not_before   INTEGER,
    repositories_seen  INTEGER NOT NULL DEFAULT 0 CHECK (repositories_seen >= 0),
    skipped            INTEGER NOT NULL DEFAULT 0 CHECK (skipped >= 0)
) STRICT;
