//! Wording for the "Backup and export" part of Settings. Pure, so it can be
//! tested without a display.

use devledger_application::export::{BackupReport, ExportReport};

fn items(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What an export did, in one or two sentences.
pub fn export_summary(report: &ExportReport) -> String {
    let place = report.folder.display();
    if report.journal_entries + report.decisions + report.next_actions == 0 {
        return format!(
            "There were no journal entries, decisions or next actions to export yet. \
             An empty export was saved in {place}."
        );
    }
    format!(
        "Exported {}, {} and {} ({}) to {place}. \
         The files are private to your account. Open README.md in that folder to start.",
        items(report.journal_entries, "journal entry", "journal entries"),
        items(report.decisions, "decision", "decisions"),
        items(report.next_actions, "next action", "next actions"),
        items(report.files, "file", "files"),
    )
}

/// What a backup did, including what it contains.
pub fn backup_summary(report: &BackupReport) -> String {
    format!(
        "Backed up the database to {}. It holds all your projects, notes and cached GitHub \
         details, so keep it private. It does not contain your GitHub token.",
        report.file.display()
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn report(entries: usize, decisions: usize, actions: usize) -> ExportReport {
        ExportReport {
            folder: PathBuf::from("/tmp/out/devledger-export-1"),
            projects: 2,
            journal_entries: entries,
            decisions,
            next_actions: actions,
            files: 7,
        }
    }

    #[test]
    fn export_summary_counts_and_pluralises() {
        let text = export_summary(&report(1, 2, 0));
        assert!(text.contains("1 journal entry, 2 decisions and 0 next actions (7 files)"));
        assert!(text.contains("/tmp/out/devledger-export-1"));
        let many = export_summary(&report(3, 1, 1));
        assert!(many.contains("3 journal entries, 1 decision and 1 next action"));
    }

    #[test]
    fn an_empty_export_says_so() {
        let text = export_summary(&report(0, 0, 0));
        assert!(text.contains("no journal entries"));
        assert!(!text.contains("Exported"));
    }

    #[test]
    fn backup_summary_names_the_file_and_warns_about_privacy() {
        let text = backup_summary(&BackupReport {
            file: PathBuf::from("/tmp/b.sqlite3"),
        });
        assert!(text.contains("/tmp/b.sqlite3"));
        assert!(text.contains("keep it private"));
        assert!(text.contains("does not contain your GitHub token"));
    }
}
