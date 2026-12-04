# 0017. Export and backup

- Status: accepted
- Date: 2026-12-04

## Context

Spec §7.2 asks for "a safe backup or export strategy for user-created notes
and decisions". The notes are the one thing DevLedger holds that cannot be
rebuilt from Git or GitHub, and they are private. Export journal entries, ADRs 
and next actions (with project names) as Markdown files plus a JSON manifest; 
a separate database backup; both in a "Backup and export" group in Settings; 
project names and descriptions included, repositories only as names that a note 
refers to, no provider cache; no import.

## Decision

### Two operations, both additive

- **Export Notes** writes a *new folder* `devledger-export-<UTC time>` inside a
  folder the person chooses. **Back Up Database** writes a *new file*
  `devledger-backup-<UTC time>.sqlite3` there. Both ask for a **folder**, not
  a file name, so there is no "replace this file?" prompt and nothing to
  confirm: neither operation can replace or modify anything that exists.
- Names are claimed with the operating system's create-only-if-absent calls
  (`mkdir`, `O_CREAT|O_EXCL`). A taken name gets `-2`, `-3`, … (up to 99, then
  an error). Two exports started together cannot write to the same place.
- Everything created is owner-only (folders 0700, files 0600): the notes are
  private, and the backup holds the whole store.
- If an export fails part-way, the folder *that call created* is removed (and
  nothing else is touched). The manifest is written **last**, so a folder
  without one is known to be unfinished.

### Export layout

```
devledger-export-20261204-101500/
├── README.md                     counts, what is where, project list
├── journal/2026-12-01-title-1a2b3c4d.md
├── decisions/<project>/ADR-0007-title.md
├── next-actions/<project>.md     checklists; _no-project.md for the rest
└── manifest.json
```

- **Journal and decision files** start with a front-matter block (values are
  JSON strings, which are valid YAML double-quoted scalars, so one escaping
  routine serves both) followed by the text. The person's own Markdown (journal
  body, the five ADR texts) is written **exactly as typed**. Text the export
  writes itself (headings, link text, checklist titles) has Markdown
  punctuation backslash-escaped, so a title like `[x](http://evil)` cannot
  become a link in the exported file.
- **Next-action details are plain text**, so they go inside a fenced block
  that is longer than any backtick run in them; a detail line that looks like a
  checklist item or a heading stays text.
- **Links between files** (ADR to the entry it mentions, ADR to its
  replacement, action to its ADR or entry) are relative and percent-encoded.
- **File names** are built from lower-cased letters and digits of titles
  (Unicode letters kept, everything else a hyphen, at most 50 characters), so
  no separator, dot or control character can come from a title. Journal files
  end with the last eight characters of the entry's id (the random part of the
  UUIDv7), so names are stable between exports. Projects that share a name get
  that id suffix on their folders; the rest do not.
  The file writer **checks every path again** (relative, plain names only, no
  repeats) and refuses the whole export otherwise.
- **`manifest.json`** (`format: "devledger-export"`, `format_version: 1`) holds
  every other fact: project records with their folder names, every journal
  entry and decision with its file, ids, dates (RFC 3339 UTC), tags, status and
  links, the *complete* record of every next action, and the repositories that
  notes refer to (id, name, provider, owner; no URL, description or
  synchronisation data). A reference to something that is not in the export is
  dropped rather than left dangling. Nothing needs the Markdown to be parsed.

### One consistent picture

`ExportStore::snapshot` reads projects (archived included), repositories,
entries, decisions and actions **in one transaction**, by reusing the same
functions the individual stores use (each is now a `pub(super)` function that
takes a connection). Rendering is pure (`application/src/export`): same
snapshot and time, same bytes.

### Database backup

- Uses SQLite's **online backup API** on the live connection, so it is
  consistent while the application runs and includes changes still in the
  write-ahead log.
- It is built beside its final name (`<name>.partial`), then **verified**
  (`PRAGMA integrity_check` must say `ok`, `user_version` must equal the
  application's schema version), switched to `journal_mode=DELETE` so it is one
  self-contained file, synced and only then renamed into place. A failed check
  removes both names this call created.
- Credentials are not in SQLite (system keyring or memory), so they are not in
  the backup. The confirmation text says so, and says the file holds private
  notes.

### Where it runs

`ExportService` (application) is synchronous, like the other SQLite-backed
services, and is called through `UiContext::call` so the GTK thread never
waits. The buttons are disabled while one runs. The writer (`export/` in
infrastructure) is the only code that touches the filesystem for exports; the
backup is implemented by `SqliteStore` because it needs the connection.

## Consequences

- **The backup holds the single connection for the whole copy.** Other reads
  and writes through the application wait until it finishes (it never blocks
  the UI thread). For a database of a few megabytes this is milliseconds; for
  very large ones (a lot of 1 MiB notes) it could be seconds. A second
  read-only connection would avoid that but can make SQLite restart the copy
  under writes; not worth it before it is measured.
- Export does not read from Git or GitHub and works offline.
- There is **no import**. The manifest is shaped so one could be added, but
  nothing promises it; the SQLite backup is the restore path (copy the file
  over `devledger.db` while the app is closed).
- `serde` and `serde_json`, already in the dependency tree, are now also
  dependencies of the application crate, because the manifest is built there
  (it is a pure function of a snapshot and easy to test). The rest of the
  application crate still has no serialisation.
- Unix-only calls are used for permissions (`std::os::unix`), which fits the
  Linux target.
- The export is a copy: editing the files changes nothing in DevLedger.

## Alternatives considered

- **A save-file dialog with an overwrite prompt.** Lets a person replace a
  file by accident, and a confirmed overwrite would still have to be refused to
  keep "never overwrite silently" simple. A folder chooser has no such state.
- **`VACUUM INTO` for the backup.** Also consistent and refuses to overwrite,
  but the online-backup API was the stated plan, and a verified copy built
  beside the final name gives the same guarantee with an explicit check.
- **A zip archive.** Adds a dependency and hides the files; a folder can be
  opened, searched and committed to Git as it is.
- **Reading through the existing stores one after another.** Cheaper, but a
  note deleted in between would leave a dangling link in the export.
- **Exporting remote metadata or the whole repository inventory.** It is cache
  of data GitHub owns and the spec keeps authority there.
