-- Phase 5: the engineering journal.
--
-- Entries stand on their own: the project, repository, commit and branch they
-- mention are optional context. Deleting a project or repository never
-- deletes the notes written about it; the link just goes away.

CREATE TABLE journal_entries (
    id            TEXT    NOT NULL PRIMARY KEY,
    title         TEXT    NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    -- Markdown source. Rendered safely by the UI; never interpreted here.
    body          TEXT    NOT NULL CHECK (length(CAST(body AS BLOB)) <= 1048576),
    project_id    TEXT    REFERENCES projects (id) ON DELETE SET NULL,
    repository_id TEXT    REFERENCES repositories (id) ON DELETE SET NULL,
    commit_id     TEXT    CHECK (commit_id IS NULL OR length(commit_id) BETWEEN 7 AND 64),
    branch        TEXT    CHECK (branch IS NULL OR length(branch) BETWEEN 1 AND 255),
    follow_up     TEXT    NOT NULL DEFAULT 'none' CHECK (follow_up IN ('none', 'open', 'done')),
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
) STRICT;

CREATE INDEX idx_journal_updated ON journal_entries (updated_at DESC);
CREATE INDEX idx_journal_project ON journal_entries (project_id) WHERE project_id IS NOT NULL;
CREATE INDEX idx_journal_repository ON journal_entries (repository_id) WHERE repository_id IS NOT NULL;
CREATE INDEX idx_journal_open ON journal_entries (updated_at DESC) WHERE follow_up = 'open';

-- Tags in the order the person wrote them.
CREATE TABLE journal_tags (
    entry_id TEXT    NOT NULL REFERENCES journal_entries (id) ON DELETE CASCADE,
    tag      TEXT    NOT NULL CHECK (length(tag) BETWEEN 1 AND 40),
    position INTEGER NOT NULL CHECK (position >= 0),
    PRIMARY KEY (entry_id, tag)
) STRICT, WITHOUT ROWID;

CREATE INDEX idx_journal_tags_tag ON journal_tags (tag);
