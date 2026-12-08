-- Phase 7: Kanban boards.
--
-- One board per project: ordered columns holding ordered tasks. A task is
-- its own thing (it is not a next action). The repository, journal entry and
-- decision it names are optional context, and deleting any of them only
-- removes the link, never the task.
--
-- Nothing here is deleted by deleting something else: a project that has a
-- board cannot be removed, and a column that holds tasks cannot be removed.
-- (The application only archives projects, and refuses to delete a column
-- that still has tasks; the database is the backstop.)
--
-- Order is stored as `position`. Positions only need to sort correctly, so
-- gaps are harmless and the store rewrites a list's positions when it moves
-- something in it.

CREATE TABLE board_columns (
    id         TEXT    NOT NULL PRIMARY KEY,
    project_id TEXT    NOT NULL REFERENCES projects (id) ON DELETE RESTRICT,
    name       TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 40),
    position   INTEGER NOT NULL CHECK (position >= 0),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    -- Exact-match backstop; the service also refuses names that differ only in case.
    UNIQUE (project_id, name)
) STRICT;

CREATE INDEX idx_board_columns_project ON board_columns (project_id, position);

CREATE TABLE board_tasks (
    id               TEXT    NOT NULL PRIMARY KEY,
    column_id        TEXT    NOT NULL REFERENCES board_columns (id) ON DELETE RESTRICT,
    title            TEXT    NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    -- Plain text. Never interpreted as Markdown or markup.
    description      TEXT    NOT NULL CHECK (length(CAST(description AS BLOB)) <= 16384),
    repository_id    TEXT    REFERENCES repositories (id) ON DELETE SET NULL,
    journal_entry_id TEXT    REFERENCES journal_entries (id) ON DELETE SET NULL,
    decision_id      TEXT    REFERENCES architectural_decisions (id) ON DELETE SET NULL,
    position         INTEGER NOT NULL CHECK (position >= 0),
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
) STRICT;

CREATE INDEX idx_board_tasks_column ON board_tasks (column_id, position);
CREATE INDEX idx_board_tasks_repository ON board_tasks (repository_id) WHERE repository_id IS NOT NULL;
CREATE INDEX idx_board_tasks_entry ON board_tasks (journal_entry_id) WHERE journal_entry_id IS NOT NULL;
CREATE INDEX idx_board_tasks_decision ON board_tasks (decision_id) WHERE decision_id IS NOT NULL;
