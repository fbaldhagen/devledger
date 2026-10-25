-- Small user preferences, stored as text key/value pairs.

CREATE TABLE app_settings (
    key   TEXT NOT NULL PRIMARY KEY CHECK (length(key) > 0),
    value TEXT NOT NULL
) STRICT, WITHOUT ROWID;
