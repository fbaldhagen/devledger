use std::fmt;
use std::sync::Arc;

use devledger_domain::common::Timestamp;
use devledger_domain::git::RepositorySnapshot;
use devledger_domain::repositories::{LocalCheckout, LocalCheckoutId};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::ports::{CheckoutState, Clock, GitClient, GitError, RepositoryScanner};

/// What was seen when a checkout was looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckoutObservation {
    Snapshot(Box<RepositorySnapshot>),
    PathMissing,
    NotARepository,
    Inaccessible,
    GitFailed(GitError),
}

/// A reading of one checkout, stamped with when it was taken. Readings are
/// never stored: Git is the authority and the state changes under our feet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutStatus {
    pub checkout_id: LocalCheckoutId,
    pub observed_at: Timestamp,
    pub observation: CheckoutObservation,
}

/// Reads the live state of checkouts.
#[derive(Clone)]
pub struct StatusService {
    git: Arc<dyn GitClient>,
    scanner: Arc<dyn RepositoryScanner>,
    clock: Arc<dyn Clock>,
    max_concurrent: usize,
}

impl fmt::Debug for StatusService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StatusService").finish_non_exhaustive()
    }
}

impl StatusService {
    #[must_use]
    pub fn new(
        git: Arc<dyn GitClient>,
        scanner: Arc<dyn RepositoryScanner>,
        clock: Arc<dyn Clock>,
        max_concurrent: usize,
    ) -> Self {
        Self {
            git,
            scanner,
            clock,
            max_concurrent: max_concurrent.max(1),
        }
    }

    /// Observes every checkout and returns the readings in the same order.
    ///
    /// Paths are probed first (cheap), so a missing folder never costs a Git
    /// process. Git is then asked about the rest, a few at a time. Dropping
    /// the returned future cancels outstanding Git processes.
    pub async fn observe(&self, checkouts: &[LocalCheckout]) -> Vec<CheckoutStatus> {
        let paths: Vec<_> = checkouts.iter().map(|c| c.path.clone()).collect();
        let scanner = Arc::clone(&self.scanner);
        let probed = tokio::task::spawn_blocking(move || {
            paths
                .iter()
                .map(|path| scanner.probe(path))
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_else(|_| vec![CheckoutState::Inaccessible; checkouts.len()]);

        let permits = Arc::new(Semaphore::new(self.max_concurrent));
        let mut tasks = JoinSet::new();
        let mut readings: Vec<Option<CheckoutStatus>> = vec![None; checkouts.len()];

        for (index, (checkout, state)) in checkouts.iter().zip(probed).enumerate() {
            let observation = match state {
                CheckoutState::Available => None,
                CheckoutState::PathMissing => Some(CheckoutObservation::PathMissing),
                CheckoutState::NotARepository => Some(CheckoutObservation::NotARepository),
                CheckoutState::Inaccessible => Some(CheckoutObservation::Inaccessible),
            };
            if let Some(observation) = observation {
                readings[index] = Some(self.stamp(checkout.id, observation));
                continue;
            }
            let (git, permits) = (Arc::clone(&self.git), Arc::clone(&permits));
            let (path, id, clock) = (checkout.path.clone(), checkout.id, Arc::clone(&self.clock));
            tasks.spawn(async move {
                let _permit = permits.acquire_owned().await.ok()?;
                let observation = match git.inspect(&path).await {
                    Ok(snapshot) => CheckoutObservation::Snapshot(Box::new(snapshot)),
                    Err(GitError::NotARepository) => CheckoutObservation::NotARepository,
                    Err(error) => CheckoutObservation::GitFailed(error),
                };
                Some((
                    index,
                    CheckoutStatus {
                        checkout_id: id,
                        observed_at: clock.now(),
                        observation,
                    },
                ))
            });
        }

        while let Some(joined) = tasks.join_next().await {
            match joined {
                Ok(Some((index, reading))) => readings[index] = Some(reading),
                Ok(None) => {}
                Err(error) => tracing::error!(%error, "status task failed"),
            }
        }

        readings
            .into_iter()
            .zip(checkouts)
            .map(|(reading, checkout)| {
                reading.unwrap_or_else(|| {
                    self.stamp(
                        checkout.id,
                        CheckoutObservation::GitFailed(GitError::Failed { code: None }),
                    )
                })
            })
            .collect()
    }

    fn stamp(
        &self,
        checkout_id: LocalCheckoutId,
        observation: CheckoutObservation,
    ) -> CheckoutStatus {
        CheckoutStatus {
            checkout_id,
            observed_at: self.clock.now(),
            observation,
        }
    }
}
