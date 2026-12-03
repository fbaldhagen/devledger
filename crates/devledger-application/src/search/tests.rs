use std::sync::{Arc, Mutex};

use super::*;
use crate::ports::{SearchHit, SearchKind, SearchStore, StoreResult};

#[derive(Default)]
struct Spy {
    seen: Mutex<Vec<(Vec<String>, usize)>>,
    rebuilt: Mutex<u32>,
}

impl SearchStore for Spy {
    fn search(&self, query: &SearchQuery, limit: usize) -> StoreResult<Vec<SearchHit>> {
        self.seen
            .lock()
            .unwrap()
            .push((query.terms().to_vec(), limit));
        Ok(vec![SearchHit {
            kind: SearchKind::Project,
            open: None,
            title: "hit".to_owned(),
            label: None,
            snippet: String::new(),
            project: None,
        }])
    }

    fn rebuild_index(&self) -> StoreResult<()> {
        *self.rebuilt.lock().unwrap() += 1;
        Ok(())
    }
}

#[test]
fn a_query_reaches_the_store_with_the_per_kind_limit() {
    let spy = Arc::new(Spy::default());
    let service = SearchService::new(spy.clone());
    assert_eq!(service.search("use sqlite").unwrap().len(), 1);
    assert_eq!(
        *spy.seen.lock().unwrap(),
        [(vec!["use".to_owned(), "sqlite".to_owned()], PER_KIND)]
    );
}

#[test]
fn text_with_nothing_searchable_never_reaches_the_store() {
    let spy = Arc::new(Spy::default());
    let service = SearchService::new(spy.clone());
    assert!(service.search("  \" - ").unwrap().is_empty());
    assert!(service.search("").unwrap().is_empty());
    assert!(spy.seen.lock().unwrap().is_empty());
}

#[test]
fn rebuilding_is_passed_through() {
    let spy = Arc::new(Spy::default());
    SearchService::new(spy.clone()).rebuild().unwrap();
    assert_eq!(*spy.rebuilt.lock().unwrap(), 1);
}
