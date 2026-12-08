use super::KanbanError;
use crate::common::{Id, Timestamp};
use crate::projects::ProjectId;

/// The longest a column's name can be, in characters.
pub const MAX_COLUMN_NAME_CHARS: usize = 40;

/// The most columns one board can have.
pub const MAX_COLUMNS: usize = 12;

/// The columns a board starts with, left to right.
pub const DEFAULT_COLUMNS: [&str; 3] = ["To do", "In progress", "Done"];

pub type ColumnId = Id<Column>;

/// A column's name: one non-empty line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnName(String);

impl ColumnName {
    pub fn new(raw: &str) -> Result<Self, KanbanError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(KanbanError::EmptyColumnName);
        }
        if trimmed.chars().any(char::is_control) {
            return Err(KanbanError::ColumnNameControlCharacters);
        }
        if trimmed.chars().count() > MAX_COLUMN_NAME_CHARS {
            return Err(KanbanError::ColumnNameTooLong {
                max: MAX_COLUMN_NAME_CHARS,
            });
        }
        Ok(Self(trimmed.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether two names are the same column name. Case does not matter
    /// ("done" and "Done" would look like one column).
    #[must_use]
    pub fn same_as(&self, other: &Self) -> bool {
        self.0.to_lowercase() == other.0.to_lowercase()
    }
}

impl std::fmt::Display for ColumnName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// One column of a project's board. Where it sits among the columns is the
/// store's listing order, not a field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub id: ColumnId,
    pub project: ProjectId,
    pub name: ColumnName,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Column {
    pub fn create(project: ProjectId, name: &str, now: Timestamp) -> Result<Self, KanbanError> {
        Ok(Self {
            id: ColumnId::generate(),
            project,
            name: ColumnName::new(name)?,
            created_at: now,
            updated_at: now,
        })
    }

    /// Renames the column. Returns whether anything changed; on an error or
    /// no change the column is untouched (the "changed" time does not move).
    pub fn rename(&mut self, name: &str, now: Timestamp) -> Result<bool, KanbanError> {
        let name = ColumnName::new(name)?;
        if name == self.name {
            return Ok(false);
        }
        self.name = name;
        self.updated_at = now;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_unix_millis(ms)
    }

    #[test]
    fn names_are_trimmed_single_lines() {
        assert_eq!(ColumnName::new("  Review ").unwrap().as_str(), "Review");
        assert_eq!(ColumnName::new(""), Err(KanbanError::EmptyColumnName));
        assert_eq!(
            ColumnName::new("a\tb"),
            Err(KanbanError::ColumnNameControlCharacters)
        );
        assert!(ColumnName::new(&"é".repeat(40)).is_ok());
        assert_eq!(
            ColumnName::new(&"é".repeat(41)),
            Err(KanbanError::ColumnNameTooLong { max: 40 })
        );
    }

    #[test]
    fn names_that_differ_only_in_case_are_the_same() {
        let a = ColumnName::new("Done").unwrap();
        assert!(a.same_as(&ColumnName::new("dONE").unwrap()));
        assert!(
            ColumnName::new("Éa")
                .unwrap()
                .same_as(&ColumnName::new("éA").unwrap())
        );
        assert!(!a.same_as(&ColumnName::new("Doing").unwrap()));
    }

    #[test]
    fn the_default_columns_are_valid_and_distinct() {
        let names: Vec<_> = DEFAULT_COLUMNS
            .iter()
            .map(|n| ColumnName::new(n).unwrap())
            .collect();
        assert_eq!(names.len(), 3);
        assert!(!names[0].same_as(&names[1]) && !names[1].same_as(&names[2]));
        assert!(DEFAULT_COLUMNS.len() <= MAX_COLUMNS);
    }

    #[test]
    fn renaming_moves_the_changed_time_only_on_a_real_change() {
        let mut column = Column::create(ProjectId::generate(), "Backlog", at(1)).unwrap();
        assert_eq!(column.rename(" Backlog ", at(2)), Ok(false));
        assert_eq!(column.updated_at, at(1));
        assert_eq!(column.rename("Ideas", at(3)), Ok(true));
        assert_eq!((column.name.as_str(), column.updated_at), ("Ideas", at(3)));
        assert_eq!(column.created_at, at(1));
        assert_eq!(column.rename("", at(4)), Err(KanbanError::EmptyColumnName));
        assert_eq!(column.name.as_str(), "Ideas");
        assert_eq!(column.updated_at, at(3));
    }
}
