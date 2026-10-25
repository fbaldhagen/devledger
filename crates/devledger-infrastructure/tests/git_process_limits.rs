//! Process-level guarantees of the Git adapter, using stub executables.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use devledger_application::ports::{GitClient, GitError};
use devledger_infrastructure::git::{GitCli, GitCliConfig};

fn stub(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn cli_with(binary: PathBuf, timeout: Duration, max_output_bytes: usize) -> GitCli {
    GitCli::new(GitCliConfig {
        binary,
        timeout,
        max_output_bytes,
        ..GitCliConfig::default()
    })
}

#[tokio::test]
async fn a_missing_binary_is_reported_as_unavailable() {
    let client = cli_with("/nonexistent/git".into(), Duration::from_secs(5), 1024);
    assert_eq!(client.version().await.unwrap_err(), GitError::Unavailable);
}

#[tokio::test]
async fn excessive_output_is_rejected_without_unbounded_memory() {
    let dir = tempfile::tempdir().unwrap();
    let binary = stub(dir.path(), "chatty-git", "head -c 3000000 /dev/zero");
    let client = cli_with(binary, Duration::from_secs(10), 100_000);

    assert_eq!(
        client.version().await.unwrap_err(),
        GitError::OutputTooLarge
    );
}

#[tokio::test]
async fn unrecognised_failures_keep_only_the_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let binary = stub(
        dir.path(),
        "odd-git",
        "echo 'fatal: surprising' >&2\nexit 3",
    );
    let client = cli_with(binary, Duration::from_secs(5), 1024);

    assert_eq!(
        client.locate_work_tree(dir.path()).await.unwrap_err(),
        GitError::Failed { code: Some(3) }
    );
}
