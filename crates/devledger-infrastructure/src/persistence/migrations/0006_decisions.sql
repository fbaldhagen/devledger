-- Phase 5: architectural decision records (ADRs).
--
-- A decision belongs to exactly one project for its whole life, and carries a
-- running number within that project ("ADR 7"). Projects are archived, never
-- deleted, so the project link is RESTRICT: if a project ever could be
-- deleted, it would be refused while it still holds decisions rather than
-- silently taking the reasoning with it. The repository link is optional
-- context and, like the journal's, simply goes away with the repository.

-- The highest number each project has ever used. Kept apart from the
-- decisions so that deleting the newest one does not free its number.
CREATE TABLE decision_counters (
    project_id  TEXT    NOT NULL PRIMARY KEY REFERENCES projects (id) ON DELETE CASCADE,
    last_number INTEGER NOT NULL CHECK (last_number >= 1)
) STRICT;

CREATE TABLE architectural_decisions (
    id            TEXT    NOT NULL PRIMARY KEY,
    project_id    TEXT    NOT NULL REFERENCES projects (id) ON DELETE RESTRICT,
    number        INTEGER NOT NULL CHECK (number >= 1),
    title         TEXT    NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    -- Markdown sources. Rendered safely by the UI; never interpreted here.
    context       TEXT    NOT NULL CHECK (length(CAST(context AS BLOB)) <= 262144),
    decision      TEXT    NOT NULL CHECK (length(CAST(decision AS BLOB)) <= 262144),
    rationale     TEXT    NOT NULL CHECK (length(CAST(rationale AS BLOB)) <= 262144),
    alternatives  TEXT    NOT NULL CHECK (length(CAST(alternatives AS BLOB)) <= 262144),
    consequences  TEXT    NOT NULL CHECK (length(CAST(consequences AS BLOB)) <= 262144),
    status        TEXT    NOT NULL DEFAULT 'proposed'
                  CHECK (status IN ('proposed', 'accepted', 'superseded', 'deprecated')),
    repository_id TEXT    REFERENCES repositories (id) ON DELETE SET NULL,
    -- The decision that replaced this one. Deleting that decision leaves this
    -- one superseded, just without the link.
    superseded_by TEXT    REFERENCES architectural_decisions (id) ON DELETE SET NULL,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    UNIQUE (project_id, number),
    CHECK (superseded_by IS NULL OR status = 'superseded'),
    CHECK (superseded_by IS NULL OR superseded_by <> id)
) STRICT;

CREATE INDEX idx_decisions_updated ON architectural_decisions (updated_at DESC);
CREATE INDEX idx_decisions_repository ON architectural_decisions (repository_id) WHERE repository_id IS NOT NULL;
CREATE INDEX idx_decisions_superseded_by ON architectural_decisions (superseded_by) WHERE superseded_by IS NOT NULL;

-- Journal entries a decision is linked to, in the order they were chosen.
-- Deleting either side removes only the link.
CREATE TABLE decision_journal_links (
    decision_id TEXT    NOT NULL REFERENCES architectural_decisions (id) ON DELETE CASCADE,
    entry_id    TEXT    NOT NULL REFERENCES journal_entries (id) ON DELETE CASCADE,
    position    INTEGER NOT NULL CHECK (position >= 0),
    PRIMARY KEY (decision_id, entry_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX idx_decision_links_entry ON decision_journal_links (entry_id);
