-- Repository discovery settings, and a case-insensitive lookup path for
-- matching a checkout's remote (`owner/name`) to an existing repository.

CREATE TABLE discovery_roots (
    path     BLOB    NOT NULL PRIMARY KEY CHECK (length(path) > 0),
    added_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE discovery_exclusions (
    path     BLOB    NOT NULL PRIMARY KEY CHECK (length(path) > 0),
    added_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE INDEX idx_repositories_remote_nocase
    ON repositories (provider, lower(owner), lower(name))
    WHERE owner IS NOT NULL;
