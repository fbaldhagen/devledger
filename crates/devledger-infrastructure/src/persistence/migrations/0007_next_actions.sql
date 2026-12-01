-- Phase 5: next actions.
--
-- Small things still to do. An action stands on its own: the project,
-- repository, journal entry and decision it names are optional context, and
-- deleting any of them only removes the link, never the action.
--
-- Whether an action is done is "completed_at IS NOT NULL"; there is no
-- separate status column that could disagree with it.

CREATE TABLE next_actions (
    id               TEXT    NOT NULL PRIMARY KEY,
    title            TEXT    NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    -- Plain text. Never interpreted as Markdown or markup.
    description      TEXT    NOT NULL CHECK (length(CAST(description AS BLOB)) <= 16384),
    project_id       TEXT    REFERENCES projects (id) ON DELETE SET NULL,
    repository_id    TEXT    REFERENCES repositories (id) ON DELETE SET NULL,
    journal_entry_id TEXT    REFERENCES journal_entries (id) ON DELETE SET NULL,
    decision_id      TEXT    REFERENCES architectural_decisions (id) ON DELETE SET NULL,
    completed_at     INTEGER,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
) STRICT;

CREATE INDEX idx_actions_project ON next_actions (project_id) WHERE project_id IS NOT NULL;
CREATE INDEX idx_actions_repository ON next_actions (repository_id) WHERE repository_id IS NOT NULL;
CREATE INDEX idx_actions_entry ON next_actions (journal_entry_id) WHERE journal_entry_id IS NOT NULL;
CREATE INDEX idx_actions_decision ON next_actions (decision_id) WHERE decision_id IS NOT NULL;
CREATE INDEX idx_actions_open ON next_actions (created_at) WHERE completed_at IS NULL;
