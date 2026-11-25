//! Integration tests for the SQLite persistence adapter, using real databases.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use devledger_application::ports::{
    ArchiveFilter, CheckoutStore, ProjectLinkStore, ProjectStore, RepositoryStore, StoreError,
};
use devledger_application::projects::ProjectService;
use devledger_application::repositories::RepositoryService;
use devledger_application::{ApplicationError, ports::Clock};
use devledger_domain::common::Timestamp;
use devledger_domain::projects::{Project, ProjectName, ProjectRepositoryLink};
use devledger_domain::repositories::{
    LocalCheckout, Provider, RemoteRepository, Repository, RepositoryName, Visibility,
};
use devledger_infrastructure::clock::SystemClock;
use devledger_infrastructure::persistence::{PersistenceError, SCHEMA_VERSION, SqliteStore};

fn ts(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(millis)
}

fn store() -> SqliteStore {
    SqliteStore::open_in_memory().unwrap()
}

fn project(name: &str) -> Project {
    Project::new(ProjectName::new(name).unwrap(), "", ts(100))
}

fn repository(name: &str) -> Repository {
    Repository::new_local(RepositoryName::new(name).unwrap(), "", ts(100))
}

fn checkout(path: impl AsRef<Path>) -> LocalCheckout {
    LocalCheckout::new(path, ts(100)).unwrap()
}

fn github_repo(name: &str, remote_id: &str) -> Repository {
    let mut repo = repository(name);
    repo.remote = Some(RemoteRepository {
        provider: Provider::GitHub,
        remote_id: Some(remote_id.to_owned()),
        owner: "octo".to_owned(),
        url: Some(format!("https://github.com/octo/{name}")),
        visibility: Some(Visibility::Private),
        default_branch: Some("main".to_owned()),
        last_synced_at: Some(ts(500)),
        details: None,
    });
    repo
}

fn link(p: &Project, r: &Repository, position: u32) -> ProjectRepositoryLink {
    ProjectRepositoryLink {
        project_id: p.id,
        repository_id: r.id,
        role: None,
        position,
    }
}

// ---------- migrations ----------

#[test]
fn migrations_set_the_schema_version() {
    assert_eq!(store().schema_version().unwrap(), SCHEMA_VERSION);
}

#[test]
fn a_database_from_a_newer_version_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("future.db");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
    }

    let error = SqliteStore::open(&path).unwrap_err();
    assert!(matches!(
        error,
        PersistenceError::UnsupportedSchemaVersion { found, supported }
            if found == SCHEMA_VERSION + 1 && supported == SCHEMA_VERSION
    ));
}

#[test]
fn data_survives_reopening_and_migration_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("devledger.db");

    let p = project("Persistent");
    {
        let store = SqliteStore::open(&path).unwrap();
        store.insert_project(&p).unwrap();
    }

    let reopened = SqliteStore::open(&path).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(reopened.get_project(p.id).unwrap(), Some(p));
}

// ---------- projects ----------

#[test]
fn project_round_trips_every_field() {
    let store = store();
    let repo = repository("r");
    store.insert_repository(&repo).unwrap();

    let mut p = Project::new(
        ProjectName::new("Ünïcode ✓").unwrap(),
        "multi\nline",
        ts(10),
    );
    store.insert_project(&p).unwrap();
    store.insert_link(&link(&p, &repo, 0)).unwrap();
    p.archive(ts(20));
    p.set_primary_repository(Some(repo.id), ts(30));
    store.update_project(&p).unwrap();

    assert_eq!(store.get_project(p.id).unwrap(), Some(p));
}

#[test]
fn projects_are_listed_by_name_ignoring_case_and_archive_filter_applies() {
    let store = store();
    let beta = project("beta");
    let alpha = project("Alpha");
    let mut archived = project("Archived");
    archived.archive(ts(1));
    for p in [&beta, &alpha, &archived] {
        store.insert_project(p).unwrap();
    }

    let active: Vec<_> = store.list_projects(ArchiveFilter::ActiveOnly).unwrap();
    assert_eq!(
        active.iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![alpha.id, beta.id]
    );

    let all = store.list_projects(ArchiveFilter::IncludeArchived).unwrap();
    assert_eq!(
        all.iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![alpha.id, archived.id, beta.id]
    );
}

#[test]
fn updating_a_missing_project_is_not_found() {
    let error = store().update_project(&project("ghost")).unwrap_err();
    assert!(matches!(error, StoreError::NotFound { entity: "project" }));
}

#[test]
fn getting_a_missing_project_returns_none() {
    assert_eq!(store().get_project(project("x").id).unwrap(), None);
}

// ---------- repositories ----------

#[test]
fn remote_metadata_round_trips() {
    let store = store();
    let repo = github_repo("api", "R_1");
    store.insert_repository(&repo).unwrap();
    assert_eq!(store.get_repository(repo.id).unwrap(), Some(repo));
}

#[test]
fn local_repository_round_trips_without_remote() {
    let store = store();
    let repo = repository("local-only");
    store.insert_repository(&repo).unwrap();
    assert_eq!(store.get_repository(repo.id).unwrap(), Some(repo));
}

#[test]
fn updating_a_repository_replaces_its_remote_metadata() {
    let store = store();
    let mut repo = repository("api");
    store.insert_repository(&repo).unwrap();

    repo.remote = github_repo("api", "R_9").remote;
    repo.updated_at = ts(900);
    store.update_repository(&repo).unwrap();

    assert_eq!(store.get_repository(repo.id).unwrap(), Some(repo));
}

#[test]
fn the_same_remote_cannot_be_recorded_twice_but_names_may_repeat() {
    let store = store();
    store.insert_repository(&github_repo("api", "R_1")).unwrap();

    let duplicate = store
        .insert_repository(&github_repo("api-renamed", "R_1"))
        .unwrap_err();
    assert!(matches!(duplicate, StoreError::Conflict { .. }));

    // Names are labels, not identifiers.
    store.insert_repository(&repository("api")).unwrap();
    store.insert_repository(&repository("api")).unwrap();
    assert_eq!(store.list_repositories().unwrap().len(), 3);
}

#[test]
fn deleting_a_repository_cleans_up_dependents_atomically() {
    let store = store();
    let repo = repository("doomed");
    let other = repository("survivor");
    let p = project("P");
    let c = {
        let mut c = checkout("/work/doomed");
        c.repository_id = Some(repo.id);
        c
    };
    store.insert_repository(&repo).unwrap();
    store.insert_repository(&other).unwrap();
    store.insert_project(&p).unwrap();
    store.insert_checkout(&c).unwrap();
    store.insert_link(&link(&p, &repo, 0)).unwrap();
    store.insert_link(&link(&p, &other, 1)).unwrap();

    let mut with_primary = store.get_project(p.id).unwrap().unwrap();
    with_primary.set_primary_repository(Some(repo.id), ts(200));
    store.update_project(&with_primary).unwrap();

    store.delete_repository(repo.id).unwrap();

    assert_eq!(store.get_repository(repo.id).unwrap(), None);
    assert_eq!(
        store.get_project(p.id).unwrap().unwrap().primary_repository,
        None
    );
    let links = store.list_links_for_project(p.id).unwrap();
    assert_eq!(
        links.iter().map(|l| l.repository_id).collect::<Vec<_>>(),
        vec![other.id]
    );

    let kept = store.get_checkout(c.id).unwrap().expect("checkout is kept");
    assert_eq!(kept.repository_id, None);
}

#[test]
fn deleting_a_missing_repository_is_not_found() {
    let error = store().delete_repository(repository("x").id).unwrap_err();
    assert!(matches!(
        error,
        StoreError::NotFound {
            entity: "repository"
        }
    ));
}

// ---------- links and the primary repository ----------

#[test]
fn primary_repository_must_be_linked_to_the_project() {
    let store = store();
    let (p, repo) = (project("P"), repository("r"));
    store.insert_project(&p).unwrap();
    store.insert_repository(&repo).unwrap();

    let mut updated = p.clone();
    updated.set_primary_repository(Some(repo.id), ts(200));
    let error = store.update_project(&updated).unwrap_err();
    assert!(matches!(error, StoreError::Conflict { .. }));

    store.insert_link(&link(&p, &repo, 0)).unwrap();
    store.update_project(&updated).unwrap();
}

#[test]
fn unlinking_clears_only_the_matching_primary() {
    let store = store();
    let (p, a, b) = (project("P"), repository("a"), repository("b"));
    store.insert_project(&p).unwrap();
    store.insert_repository(&a).unwrap();
    store.insert_repository(&b).unwrap();
    store.insert_link(&link(&p, &a, 0)).unwrap();
    store.insert_link(&link(&p, &b, 1)).unwrap();

    let mut primary = p.clone();
    primary.set_primary_repository(Some(a.id), ts(200));
    store.update_project(&primary).unwrap();

    store.delete_link(p.id, b.id).unwrap();
    assert_eq!(
        store.get_project(p.id).unwrap().unwrap().primary_repository,
        Some(a.id)
    );

    store.delete_link(p.id, a.id).unwrap();
    assert_eq!(
        store.get_project(p.id).unwrap().unwrap().primary_repository,
        None
    );

    let missing = store.delete_link(p.id, a.id).unwrap_err();
    assert!(matches!(missing, StoreError::NotFound { entity: "link" }));
}

#[test]
fn links_require_existing_endpoints_and_cannot_repeat() {
    let store = store();
    let (p, repo) = (project("P"), repository("r"));
    store.insert_project(&p).unwrap();

    let dangling = store.insert_link(&link(&p, &repo, 0)).unwrap_err();
    assert!(matches!(dangling, StoreError::Conflict { .. }));

    store.insert_repository(&repo).unwrap();
    store.insert_link(&link(&p, &repo, 0)).unwrap();
    let duplicate = store.insert_link(&link(&p, &repo, 1)).unwrap_err();
    assert!(matches!(duplicate, StoreError::Conflict { .. }));
}

#[test]
fn a_repository_can_belong_to_several_projects() {
    let store = store();
    let (p1, p2, repo) = (project("One"), project("Two"), repository("shared"));
    store.insert_project(&p1).unwrap();
    store.insert_project(&p2).unwrap();
    store.insert_repository(&repo).unwrap();
    store.insert_link(&link(&p1, &repo, 0)).unwrap();
    store.insert_link(&link(&p2, &repo, 0)).unwrap();

    assert_eq!(store.list_links_for_repository(repo.id).unwrap().len(), 2);
}

#[test]
fn links_are_returned_in_position_order_with_roles() {
    let store = store();
    let (p, a, b) = (project("P"), repository("a"), repository("b"));
    store.insert_project(&p).unwrap();
    store.insert_repository(&a).unwrap();
    store.insert_repository(&b).unwrap();

    let mut second = link(&p, &b, 0);
    second.role = Some("backend".to_owned());
    store.insert_link(&link(&p, &a, 5)).unwrap();
    store.insert_link(&second).unwrap();

    let links = store.list_links_for_project(p.id).unwrap();
    assert_eq!(links, vec![second, link(&p, &a, 5)]);
}

// ---------- checkouts ----------

#[test]
fn paths_with_spaces_and_non_utf8_bytes_round_trip() {
    let store = store();
    let weird = PathBuf::from(OsString::from_vec(b"/work/bad\xff\xfename".to_vec()));
    let spaced = checkout("/work/my project/données");
    let raw = checkout(&weird);
    store.insert_checkout(&spaced).unwrap();
    store.insert_checkout(&raw).unwrap();

    assert_eq!(store.find_checkout_by_path(&weird).unwrap(), Some(raw));
    assert_eq!(
        store
            .find_checkout_by_path(Path::new("/work/my project/données"))
            .unwrap(),
        Some(spaced)
    );
    assert_eq!(
        store.find_checkout_by_path(Path::new("/nope")).unwrap(),
        None
    );
}

#[test]
fn checkout_paths_are_unique_and_listed_in_path_order() {
    let store = store();
    store.insert_checkout(&checkout("/b")).unwrap();
    store.insert_checkout(&checkout("/a")).unwrap();

    let duplicate = store.insert_checkout(&checkout("/a")).unwrap_err();
    assert!(matches!(duplicate, StoreError::Conflict { .. }));

    let paths: Vec<_> = store
        .list_checkouts()
        .unwrap()
        .into_iter()
        .map(|c| c.path)
        .collect();
    assert_eq!(paths, vec![PathBuf::from("/a"), PathBuf::from("/b")]);
}

#[test]
fn checkouts_must_reference_existing_repositories() {
    let store = store();
    let mut c = checkout("/work/x");
    c.repository_id = Some(repository("ghost").id);
    assert!(matches!(
        store.insert_checkout(&c).unwrap_err(),
        StoreError::Conflict { .. }
    ));
}

#[test]
fn checkouts_can_be_updated_filtered_and_deleted() {
    let store = store();
    let repo = repository("r");
    store.insert_repository(&repo).unwrap();
    let mut c = checkout("/work/r");
    store.insert_checkout(&c).unwrap();
    assert_eq!(
        store.list_checkouts_for_repository(repo.id).unwrap(),
        [] as [devledger_domain::repositories::LocalCheckout; 0]
    );

    c.repository_id = Some(repo.id);
    c.display_name = Some("main".to_owned());
    store.update_checkout(&c).unwrap();
    assert_eq!(
        store.list_checkouts_for_repository(repo.id).unwrap(),
        vec![c.clone()]
    );

    store.delete_checkout(c.id).unwrap();
    assert!(matches!(
        store.delete_checkout(c.id).unwrap_err(),
        StoreError::NotFound { entity: "checkout" }
    ));
}

// ---------- services over the real store ----------

#[test]
fn services_work_end_to_end_against_sqlite() {
    let store = Arc::new(store());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let projects = ProjectService::new(store.clone(), store.clone(), store.clone(), clock.clone());
    let repositories = RepositoryService::new(store.clone(), store, clock);

    let project = projects.create_project("DevLedger", "the app").unwrap();
    let repo = repositories
        .create_local_repository("devledger", "")
        .unwrap();
    repositories
        .add_checkout(Path::new("/work/devledger"), Some(repo.id), None)
        .unwrap();
    projects
        .link_repository(project.id, repo.id, Some("app"))
        .unwrap();
    projects
        .set_primary_repository(project.id, Some(repo.id))
        .unwrap();

    let duplicate = repositories.add_checkout(Path::new("/work/devledger/"), None, None);
    assert!(matches!(duplicate, Err(ApplicationError::Conflict { .. })));

    projects.unlink_repository(project.id, repo.id).unwrap();
    assert_eq!(
        projects.get_project(project.id).unwrap().primary_repository,
        None
    );
}

// ---------- discovery settings and registration (schema v2) ----------

use devledger_application::ports::DiscoverySettingsStore;
use devledger_domain::discovery::{DiscoveryExclusion, DiscoveryRoot};

#[test]
fn discovery_settings_round_trip_in_path_order_and_survive_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("devledger.db");
    let odd = PathBuf::from(OsString::from_vec(b"/src/bad\xffname".to_vec()));
    {
        let store = SqliteStore::open(&path).unwrap();
        store
            .add_root(&DiscoveryRoot::new(Path::new("/work/b"), ts(2)).unwrap())
            .unwrap();
        store
            .add_root(&DiscoveryRoot::new(Path::new("/work/a"), ts(1)).unwrap())
            .unwrap();
        store
            .add_root(&DiscoveryRoot::new(&odd, ts(3)).unwrap())
            .unwrap();
        store
            .add_exclusion(&DiscoveryExclusion::new(Path::new("/work/a/vendor"), ts(4)).unwrap())
            .unwrap();
    }

    let store = SqliteStore::open(&path).unwrap();
    let roots: Vec<_> = store
        .list_roots()
        .unwrap()
        .into_iter()
        .map(|r| r.path)
        .collect();
    // Ordered bytewise: "/src/..." sorts before "/work/...".
    assert_eq!(
        roots,
        vec![odd, PathBuf::from("/work/a"), PathBuf::from("/work/b")]
    );
    assert_eq!(
        store.list_exclusions().unwrap()[0].path,
        Path::new("/work/a/vendor")
    );
}

#[test]
fn discovery_settings_reject_duplicates_and_report_missing_entries() {
    let store = store();
    let root = DiscoveryRoot::new(Path::new("/work"), ts(1)).unwrap();
    store.add_root(&root).unwrap();

    assert!(matches!(
        store.add_root(&root).unwrap_err(),
        StoreError::Conflict { .. }
    ));
    store.remove_root(Path::new("/work")).unwrap();
    assert!(matches!(
        store.remove_root(Path::new("/work")).unwrap_err(),
        StoreError::NotFound {
            entity: "discovery root"
        }
    ));
    assert!(matches!(
        store.remove_exclusion(Path::new("/nope")).unwrap_err(),
        StoreError::NotFound {
            entity: "exclusion"
        }
    ));
}

#[test]
fn repositories_are_found_by_remote_ignoring_case() {
    let store = store();
    let repo = github_repo("MyApp", "R_7");
    store.insert_repository(&repo).unwrap();
    store.insert_repository(&repository("MyApp")).unwrap(); // local-only twin

    let found = store
        .find_repository_by_remote(Provider::GitHub, "OCTO", "myapp")
        .unwrap();
    assert_eq!(found.map(|r| r.id), Some(repo.id));
    assert_eq!(
        store
            .find_repository_by_remote(Provider::GitHub, "octo", "other")
            .unwrap(),
        None
    );
    assert_eq!(
        store
            .find_repository_by_remote(Provider::GitHub, "someone", "MyApp")
            .unwrap(),
        None
    );
}

#[test]
fn touching_checkouts_updates_only_the_given_ones() {
    let store = store();
    let (a, b) = (checkout("/work/a"), checkout("/work/b"));
    store.insert_checkout(&a).unwrap();
    store.insert_checkout(&b).unwrap();

    store.touch_checkouts(&[a.id], ts(9_000)).unwrap();
    store.touch_checkouts(&[], ts(1)).unwrap();

    assert_eq!(
        store
            .get_checkout(a.id)
            .unwrap()
            .unwrap()
            .last_discovered_at,
        ts(9_000)
    );
    assert_eq!(
        store
            .get_checkout(b.id)
            .unwrap()
            .unwrap()
            .last_discovered_at,
        ts(100)
    );
}

#[test]
fn registering_a_checkout_with_a_new_repository_is_atomic() {
    let store = store();
    let first = repository("first");
    let mut c1 = checkout("/work/same");
    c1.repository_id = Some(first.id);
    store.register_checkout(Some(&first), &c1).unwrap();
    assert!(store.get_repository(first.id).unwrap().is_some());

    // Same path again: the new repository must not survive the failed write.
    let second = repository("second");
    let mut c2 = checkout("/work/same");
    c2.repository_id = Some(second.id);
    let error = store.register_checkout(Some(&second), &c2).unwrap_err();

    assert!(matches!(error, StoreError::Conflict { .. }));
    assert_eq!(
        store.get_repository(second.id).unwrap(),
        None,
        "rolled back"
    );
    assert_eq!(store.list_repositories().unwrap().len(), 1);
}

#[test]
fn registering_a_checkout_for_an_existing_repository_adds_no_repository() {
    let store = store();
    let repo = repository("shared");
    store.insert_repository(&repo).unwrap();
    let mut c = checkout("/work/second-clone");
    c.repository_id = Some(repo.id);

    store.register_checkout(None, &c).unwrap();

    assert_eq!(store.list_repositories().unwrap().len(), 1);
    assert_eq!(
        store.list_checkouts_for_repository(repo.id).unwrap().len(),
        1
    );
}

#[test]
fn a_version_one_database_with_data_upgrades_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    let project_id = project("Pre-existing").id;
    {
        // Build a database exactly as the first release left it.
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(include_str!(
                "../src/persistence/migrations/0001_initial.sql"
            ))
            .unwrap();
        connection
            .execute(
                "INSERT INTO projects (id, name, created_at, updated_at) VALUES (?1, 'Old', 1, 1)",
                [project_id.to_string()],
            )
            .unwrap();
        connection.pragma_update(None, "user_version", 1).unwrap();
    }

    let store = SqliteStore::open(&path).unwrap();

    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(
        store
            .get_project(project_id)
            .unwrap()
            .unwrap()
            .name
            .as_str(),
        "Old"
    );
    assert!(
        store.list_roots().unwrap().is_empty(),
        "the new tables exist"
    );
}

#[test]
fn preferences_are_stored_updated_and_persist() {
    use devledger_application::ports::PreferencesStore;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefs.db");
    {
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.get_preference("k").unwrap(), None);
        store.set_preference("k", "one").unwrap();
        store.set_preference("k", "two").unwrap();
        store.set_preference("other", "x").unwrap();
    }
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.get_preference("k").unwrap().as_deref(), Some("two"));
    assert_eq!(store.get_preference("other").unwrap().as_deref(), Some("x"));
}
