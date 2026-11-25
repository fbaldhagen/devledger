//! Deciding what a listing changes in the repository inventory (pure).

use std::collections::HashMap;

use devledger_domain::common::Timestamp;
use devledger_domain::repositories::{Provider, RemoteDetails, RemoteRepository, Repository};

use crate::ports::RemoteRepositoryInfo;

/// The repository records a listing creates and changes.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Plan {
    pub insert: Vec<Repository>,
    /// Every repository the listing mentioned that already had a record.
    /// Each is rewritten so its "last seen" time moves, though only those
    /// counted in `changed` differ in anything a person would notice.
    pub update: Vec<Repository>,
    pub changed: usize,
}

/// Matches `listing` against `existing` repository records.
///
/// A listed repository belongs to the record that already carries its
/// numeric id (stable across renames and transfers). Failing that it adopts
/// the oldest record that is known only by `owner/name` (such as one created
/// from a checkout's remote URL), so repositories someone registered locally
/// are not duplicated. Anything else is new. Records are never removed: a
/// repository missing from a listing is shown as "not listed", not deleted.
pub(super) fn plan(
    existing: &[Repository],
    listing: &[&RemoteRepositoryInfo],
    now: Timestamp,
) -> Plan {
    let mut by_id: HashMap<&str, usize> = HashMap::new();
    let mut by_name: HashMap<(String, String), usize> = HashMap::new();
    let mut oldest_first: Vec<usize> = (0..existing.len()).collect();
    oldest_first.sort_by_key(|&i| (existing[i].created_at, existing[i].id.to_string()));
    for i in oldest_first {
        let Some(remote) = github_remote(&existing[i]) else {
            continue;
        };
        match &remote.remote_id {
            Some(id) => {
                by_id.entry(id.as_str()).or_insert(i);
            }
            None => {
                by_name
                    .entry(name_key(&remote.owner, existing[i].name.as_str()))
                    .or_insert(i);
            }
        }
    }

    let mut plan = Plan::default();
    for info in listing {
        let target = by_id
            .get(info.remote_id.as_str())
            .copied()
            // Consumed, so one record is adopted by at most one listing entry.
            .or_else(|| by_name.remove(&name_key(&info.owner, info.name.as_str())));
        if let Some(i) = target {
            let before = &existing[i];
            let mut after = before.clone();
            apply(&mut after, info, now);
            if differs_visibly(before, &after) {
                after.updated_at = now;
                plan.changed += 1;
            }
            plan.update.push(after);
        } else {
            let mut repository = Repository::new_local(info.name.clone(), "", now);
            apply(&mut repository, info, now);
            plan.insert.push(repository);
        }
    }
    plan
}

fn github_remote(repository: &Repository) -> Option<&RemoteRepository> {
    repository
        .remote
        .as_ref()
        .filter(|remote| remote.provider == Provider::GitHub)
}

fn name_key(owner: &str, name: &str) -> (String, String) {
    (owner.to_lowercase(), name.to_lowercase())
}

/// Copies what the provider reported onto `repository`. The person's own
/// description is left alone.
fn apply(repository: &mut Repository, info: &RemoteRepositoryInfo, now: Timestamp) {
    repository.name = info.name.clone();
    let previous = repository.remote.take();
    repository.remote = Some(RemoteRepository {
        provider: Provider::GitHub,
        remote_id: Some(info.remote_id.clone()),
        owner: info.owner.clone(),
        // Keep what was known when GitHub gave nothing better.
        url: info
            .url
            .clone()
            .or_else(|| previous.as_ref().and_then(|p| p.url.clone())),
        visibility: Some(info.visibility),
        default_branch: info
            .default_branch
            .clone()
            .or_else(|| previous.as_ref().and_then(|p| p.default_branch.clone())),
        last_synced_at: Some(now),
        details: Some(RemoteDetails {
            description: info.description.clone(),
            language: info.language.clone(),
            is_fork: info.is_fork,
            is_archived: info.is_archived,
            pushed_at: info.pushed_at,
            owner_kind: info.owner_kind,
            owner_id: info.owner_id,
        }),
    });
}

/// Whether anything but the "last seen" time changed.
fn differs_visibly(before: &Repository, after: &Repository) -> bool {
    let neutral = |repository: &Repository| {
        let mut copy = repository.clone();
        if let Some(remote) = copy.remote.as_mut() {
            remote.last_synced_at = None;
        }
        copy
    };
    neutral(before) != neutral(after)
}

#[cfg(test)]
mod tests {
    use devledger_domain::repositories::{OwnerKind, RepositoryName, Visibility};

    use super::*;

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    fn info(id: &str, owner: &str, name: &str) -> RemoteRepositoryInfo {
        RemoteRepositoryInfo {
            remote_id: id.to_owned(),
            owner: owner.to_owned(),
            owner_id: 7,
            owner_kind: OwnerKind::User,
            name: RepositoryName::new(name).unwrap(),
            description: Some("from GitHub".to_owned()),
            url: Some(format!("https://github.com/{owner}/{name}")),
            visibility: Visibility::Public,
            default_branch: Some("main".to_owned()),
            language: Some("Rust".to_owned()),
            is_fork: false,
            is_archived: false,
            pushed_at: None,
        }
    }

    /// A record as discovery makes it from a checkout's remote URL.
    fn from_url(owner: &str, name: &str, created: i64) -> Repository {
        let mut repository =
            Repository::new_local(RepositoryName::new(name).unwrap(), "my notes", at(created));
        repository.remote = Some(RemoteRepository {
            provider: Provider::GitHub,
            remote_id: None,
            owner: owner.to_owned(),
            url: Some(format!("https://github.com/{owner}/{name}")),
            visibility: None,
            default_branch: None,
            last_synced_at: None,
            details: None,
        });
        repository
    }

    fn run(existing: &[Repository], listing: &[RemoteRepositoryInfo]) -> Plan {
        let refs: Vec<_> = listing.iter().collect();
        plan(existing, &refs, at(1_000))
    }

    #[test]
    fn unknown_repositories_are_new_and_carry_provider_facts() {
        let plan = run(&[], &[info("1", "octo", "hello")]);

        assert_eq!(plan.insert.len(), 1);
        assert!(plan.update.is_empty());
        let repository = &plan.insert[0];
        assert_eq!(
            repository.description, "",
            "the person's own text starts empty"
        );
        let remote = repository.remote.as_ref().unwrap();
        assert_eq!(remote.remote_id.as_deref(), Some("1"));
        assert_eq!(remote.last_synced_at, Some(at(1_000)));
        let details = remote.details.as_ref().unwrap();
        assert_eq!(details.description.as_deref(), Some("from GitHub"));
        assert_eq!(details.language.as_deref(), Some("Rust"));
    }

    #[test]
    fn a_record_known_only_by_its_url_is_adopted_not_duplicated() {
        let local = from_url("Octo", "Hello", 5);

        let plan = run(std::slice::from_ref(&local), &[info("1", "octo", "hello")]);

        assert!(plan.insert.is_empty());
        let adopted = &plan.update[0];
        assert_eq!(
            adopted.id, local.id,
            "the same record, so its checkouts stay linked"
        );
        assert_eq!(adopted.description, "my notes", "never overwritten");
        assert_eq!(adopted.name.as_str(), "hello", "GitHub's spelling wins");
        assert_eq!(
            adopted.remote.as_ref().unwrap().remote_id.as_deref(),
            Some("1")
        );
        assert_eq!(adopted.updated_at, at(1_000));
        assert_eq!(plan.changed, 1);
    }

    #[test]
    fn a_renamed_repository_is_followed_by_its_id() {
        let mut local = from_url("octo", "old-name", 5);
        local.remote.as_mut().unwrap().remote_id = Some("1".to_owned());

        let plan = run(
            std::slice::from_ref(&local),
            &[info("1", "new-owner", "new-name")],
        );

        assert!(plan.insert.is_empty());
        let updated = &plan.update[0];
        assert_eq!(updated.id, local.id);
        assert_eq!(updated.name.as_str(), "new-name");
        assert_eq!(updated.remote.as_ref().unwrap().owner, "new-owner");
    }

    #[test]
    fn a_new_repository_with_a_reused_name_is_not_confused_with_the_old_one() {
        // The record with id 1 was deleted on GitHub and someone created a
        // different repository (id 2) with the same name.
        let mut old = from_url("octo", "app", 5);
        old.remote.as_mut().unwrap().remote_id = Some("1".to_owned());

        let plan = run(std::slice::from_ref(&old), &[info("2", "octo", "app")]);

        assert_eq!(plan.insert.len(), 1, "a different repository");
        assert!(plan.update.is_empty(), "the old record is left as it was");
    }

    #[test]
    fn the_oldest_duplicate_url_record_is_adopted_and_others_are_left() {
        let older = from_url("octo", "app", 1);
        let newer = from_url("octo", "app", 2);

        let plan = run(&[newer.clone(), older.clone()], &[info("1", "octo", "app")]);

        assert_eq!(plan.update.len(), 1);
        assert_eq!(plan.update[0].id, older.id);
        assert!(plan.insert.is_empty());
    }

    #[test]
    fn one_record_is_adopted_by_only_one_listed_repository() {
        let local = from_url("octo", "app", 1);

        let plan = run(
            std::slice::from_ref(&local),
            &[info("1", "octo", "app"), info("2", "octo", "app")],
        );

        assert_eq!(plan.update.len(), 1);
        assert_eq!(plan.insert.len(), 1);
    }

    #[test]
    fn other_providers_and_local_only_records_are_never_matched() {
        let local_only = Repository::new_local(RepositoryName::new("app").unwrap(), "", at(1));

        let plan = run(&[local_only], &[info("1", "octo", "app")]);

        assert_eq!(plan.insert.len(), 1);
        assert!(plan.update.is_empty());
    }

    #[test]
    fn an_unchanged_repository_is_rewritten_for_its_time_but_not_counted_as_changed() {
        let first = run(&[], &[info("1", "octo", "app")]);
        let stored = first.insert[0].clone();

        let mut again = plan(
            std::slice::from_ref(&stored),
            &[&info("1", "octo", "app")],
            at(9_000),
        );

        assert_eq!(again.changed, 0);
        let repository = again.update.pop().unwrap();
        assert_eq!(repository.updated_at, stored.updated_at, "untouched");
        assert_eq!(
            repository.remote.unwrap().last_synced_at,
            Some(at(9_000)),
            "but seen again"
        );
    }

    #[test]
    fn missing_provider_fields_do_not_erase_what_was_known() {
        let mut local = from_url("octo", "app", 1);
        local.remote.as_mut().unwrap().default_branch = Some("develop".to_owned());
        let mut sparse = info("1", "octo", "app");
        sparse.url = None;
        sparse.default_branch = None;

        let plan = run(std::slice::from_ref(&local), &[sparse]);

        let remote = plan.update[0].remote.as_ref().unwrap();
        assert_eq!(remote.default_branch.as_deref(), Some("develop"));
        assert_eq!(remote.url.as_deref(), Some("https://github.com/octo/app"));
    }
}
