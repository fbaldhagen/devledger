-- Phase 5: unified full-text search (SQLite FTS5).
--
-- One *external-content* FTS5 index per kind of thing, each reading the text
-- straight from its own table, so nothing is stored twice and the index
-- cannot hold anything the table does not. AFTER INSERT/UPDATE/DELETE
-- triggers keep every index in step, whichever code path writes the rows
-- (remote sync, services, tests). Only application-owned data and provider
-- metadata are indexed; never source files, diffs or commits.
--
-- Tokenizer: unicode61 with diacritics removed, so "cafe" finds "café", and
-- case-insensitive. Titles are weighted above bodies at query time.

-- Journal tags live in another table; the store keeps them as one string on
-- the entry, in the same statement that writes the entry, so the journal
-- index can see them without a trigger per tag.
ALTER TABLE journal_entries ADD COLUMN tags_text TEXT NOT NULL DEFAULT '';
UPDATE journal_entries
   SET tags_text = coalesce((SELECT group_concat(tag, ' ')
                               FROM (SELECT tag FROM journal_tags t
                                      WHERE t.entry_id = journal_entries.id
                                      ORDER BY position)), '');

-- ---------- projects ----------
CREATE VIRTUAL TABLE search_projects USING fts5(
    name, description,
    content = 'projects', content_rowid = 'rowid',
    tokenize = 'unicode61 remove_diacritics 2');

CREATE TRIGGER search_projects_ai AFTER INSERT ON projects BEGIN
    INSERT INTO search_projects (rowid, name, description)
    VALUES (new.rowid, new.name, new.description);
END;
CREATE TRIGGER search_projects_ad AFTER DELETE ON projects BEGIN
    INSERT INTO search_projects (search_projects, rowid, name, description)
    VALUES ('delete', old.rowid, old.name, old.description);
END;
CREATE TRIGGER search_projects_au AFTER UPDATE OF name, description ON projects BEGIN
    INSERT INTO search_projects (search_projects, rowid, name, description)
    VALUES ('delete', old.rowid, old.name, old.description);
    INSERT INTO search_projects (rowid, name, description)
    VALUES (new.rowid, new.name, new.description);
END;

-- ---------- repositories ----------
CREATE VIRTUAL TABLE search_repositories USING fts5(
    name, owner, description, remote_description, remote_language,
    content = 'repositories', content_rowid = 'rowid',
    tokenize = 'unicode61 remove_diacritics 2');

CREATE TRIGGER search_repositories_ai AFTER INSERT ON repositories BEGIN
    INSERT INTO search_repositories
        (rowid, name, owner, description, remote_description, remote_language)
    VALUES (new.rowid, new.name, new.owner, new.description,
            new.remote_description, new.remote_language);
END;
CREATE TRIGGER search_repositories_ad AFTER DELETE ON repositories BEGIN
    INSERT INTO search_repositories
        (search_repositories, rowid, name, owner, description,
         remote_description, remote_language)
    VALUES ('delete', old.rowid, old.name, old.owner, old.description,
            old.remote_description, old.remote_language);
END;
CREATE TRIGGER search_repositories_au
    AFTER UPDATE OF name, owner, description, remote_description, remote_language
    ON repositories BEGIN
    INSERT INTO search_repositories
        (search_repositories, rowid, name, owner, description,
         remote_description, remote_language)
    VALUES ('delete', old.rowid, old.name, old.owner, old.description,
            old.remote_description, old.remote_language);
    INSERT INTO search_repositories
        (rowid, name, owner, description, remote_description, remote_language)
    VALUES (new.rowid, new.name, new.owner, new.description,
            new.remote_description, new.remote_language);
END;

-- ---------- journal entries ----------
-- The index column is named like the table column it reads (external content).
CREATE VIRTUAL TABLE search_journal USING fts5(
    title, body, tags_text,
    content = 'journal_entries', content_rowid = 'rowid',
    tokenize = 'unicode61 remove_diacritics 2');

CREATE TRIGGER search_journal_ai AFTER INSERT ON journal_entries BEGIN
    INSERT INTO search_journal (rowid, title, body, tags_text)
    VALUES (new.rowid, new.title, new.body, new.tags_text);
END;
CREATE TRIGGER search_journal_ad AFTER DELETE ON journal_entries BEGIN
    INSERT INTO search_journal (search_journal, rowid, title, body, tags_text)
    VALUES ('delete', old.rowid, old.title, old.body, old.tags_text);
END;
CREATE TRIGGER search_journal_au AFTER UPDATE OF title, body, tags_text ON journal_entries BEGIN
    INSERT INTO search_journal (search_journal, rowid, title, body, tags_text)
    VALUES ('delete', old.rowid, old.title, old.body, old.tags_text);
    INSERT INTO search_journal (rowid, title, body, tags_text)
    VALUES (new.rowid, new.title, new.body, new.tags_text);
END;

-- ---------- architectural decisions ----------
CREATE VIRTUAL TABLE search_decisions USING fts5(
    title, context, decision, rationale, alternatives, consequences,
    content = 'architectural_decisions', content_rowid = 'rowid',
    tokenize = 'unicode61 remove_diacritics 2');

CREATE TRIGGER search_decisions_ai AFTER INSERT ON architectural_decisions BEGIN
    INSERT INTO search_decisions
        (rowid, title, context, decision, rationale, alternatives, consequences)
    VALUES (new.rowid, new.title, new.context, new.decision, new.rationale,
            new.alternatives, new.consequences);
END;
CREATE TRIGGER search_decisions_ad AFTER DELETE ON architectural_decisions BEGIN
    INSERT INTO search_decisions
        (search_decisions, rowid, title, context, decision, rationale,
         alternatives, consequences)
    VALUES ('delete', old.rowid, old.title, old.context, old.decision,
            old.rationale, old.alternatives, old.consequences);
END;
CREATE TRIGGER search_decisions_au
    AFTER UPDATE OF title, context, decision, rationale, alternatives, consequences
    ON architectural_decisions BEGIN
    INSERT INTO search_decisions
        (search_decisions, rowid, title, context, decision, rationale,
         alternatives, consequences)
    VALUES ('delete', old.rowid, old.title, old.context, old.decision,
            old.rationale, old.alternatives, old.consequences);
    INSERT INTO search_decisions
        (rowid, title, context, decision, rationale, alternatives, consequences)
    VALUES (new.rowid, new.title, new.context, new.decision, new.rationale,
            new.alternatives, new.consequences);
END;

-- ---------- next actions ----------
CREATE VIRTUAL TABLE search_actions USING fts5(
    title, description,
    content = 'next_actions', content_rowid = 'rowid',
    tokenize = 'unicode61 remove_diacritics 2');

CREATE TRIGGER search_actions_ai AFTER INSERT ON next_actions BEGIN
    INSERT INTO search_actions (rowid, title, description)
    VALUES (new.rowid, new.title, new.description);
END;
CREATE TRIGGER search_actions_ad AFTER DELETE ON next_actions BEGIN
    INSERT INTO search_actions (search_actions, rowid, title, description)
    VALUES ('delete', old.rowid, old.title, old.description);
END;
CREATE TRIGGER search_actions_au AFTER UPDATE OF title, description ON next_actions BEGIN
    INSERT INTO search_actions (search_actions, rowid, title, description)
    VALUES ('delete', old.rowid, old.title, old.description);
    INSERT INTO search_actions (rowid, title, description)
    VALUES (new.rowid, new.title, new.description);
END;

-- Index everything that already exists.
INSERT INTO search_projects (search_projects) VALUES ('rebuild');
INSERT INTO search_repositories (search_repositories) VALUES ('rebuild');
INSERT INTO search_journal (search_journal) VALUES ('rebuild');
INSERT INTO search_decisions (search_decisions) VALUES ('rebuild');
INSERT INTO search_actions (search_actions) VALUES ('rebuild');
