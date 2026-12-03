use std::sync::Arc;

use super::SearchQuery;
use crate::error::ApplicationResult;
use crate::ports::{SearchHit, SearchStore};

/// How many results of each kind a search returns.
pub const PER_KIND: usize = 8;

/// Use cases for search. Synchronous (SQLite); call from the UI through the
/// blocking-work helper.
#[derive(Clone)]
pub struct SearchService {
    store: Arc<dyn SearchStore>,
}

impl std::fmt::Debug for SearchService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchService").finish_non_exhaustive()
    }
}

impl SearchService {
    #[must_use]
    pub fn new(store: Arc<dyn SearchStore>) -> Self {
        Self { store }
    }

    /// Finds things matching every word of `text`. Text with nothing
    /// searchable in it finds nothing. Results are grouped by kind.
    pub fn search(&self, text: &str) -> ApplicationResult<Vec<SearchHit>> {
        let Some(query) = SearchQuery::parse(text) else {
            return Ok(Vec::new());
        };
        Ok(self.store.search(&query, PER_KIND)?)
    }

    /// Rebuilds the indexes from the data (a repair, not routine upkeep).
    pub fn rebuild(&self) -> ApplicationResult<()> {
        Ok(self.store.rebuild_index()?)
    }
}
