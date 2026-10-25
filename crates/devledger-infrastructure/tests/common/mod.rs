//! Helpers shared by integration tests. Each test binary uses a subset.
#![allow(dead_code)]

use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::Command;

use devledger_infrastructure::git::{GitCli, GitCliConfig};

/// Environment that isolates Git from the developer's own configuration.
pub fn git_env() -> Vec<(OsString, OsString)> {
    [
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_AUTHOR_NAME", "Test"),
        ("GIT_AUTHOR_EMAIL", "test@example.invalid"),
        ("GIT_COMMITTER_NAME", "Test"),
        ("GIT_COMMITTER_EMAIL", "test@example.invalid"),
        ("GIT_TERMINAL_PROMPT", "0"),
    ]
    .into_iter()
    .map(|(k, v)| (OsString::from(k), OsString::from(v)))
    .collect()
}

pub fn cli() -> GitCli {
    GitCli::new(GitCliConfig {
        env: git_env(),
        ..GitCliConfig::default()
    })
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(args)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap());
    for (key, value) in git_env() {
        command.env(key, value);
    }
    command
}

/// Runs real Git and asserts success. Returns trimmed standard output.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = command(dir, args).output().expect("git can be started");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Runs real Git and returns whether it succeeded (for expected conflicts).
pub fn git_status_ok(dir: &Path, args: &[&str]) -> bool {
    command(dir, args)
        .output()
        .expect("git can be started")
        .status
        .success()
}

/// Creates an empty repository whose initial branch is `main`.
pub fn init_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    git(dir, &["symbolic-ref", "HEAD", "refs/heads/main"]);
}

pub fn commit_file(dir: &Path, name: &str, content: &str) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
    git(dir, &["add", "--", name]);
    git(dir, &["commit", "-q", "-m", &format!("update {name}")]);
}

/// A bare "remote" plus a working clone with `main` pushed and tracked.
pub struct RemotePair {
    pub root: tempfile::TempDir,
    pub remote: std::path::PathBuf,
    pub work: std::path::PathBuf,
}

pub fn remote_pair() -> RemotePair {
    let root = tempfile::tempdir().unwrap();
    let remote = root.path().join("remote.git");
    fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "-q", "--bare"]);
    git(&remote, &["symbolic-ref", "HEAD", "refs/heads/main"]);

    let work = root.path().join("work");
    init_repo(&work);
    commit_file(&work, "a.txt", "one");
    git(
        &work,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&work, &["push", "-q", "-u", "origin", "main"]);
    RemotePair { root, remote, work }
}

/// A second clone of the remote, to simulate another developer.
pub fn clone_remote(pair: &RemotePair) -> std::path::PathBuf {
    let other = pair.root.path().join("other");
    git(
        pair.root.path(),
        &["clone", "-q", pair.remote.to_str().unwrap(), "other"],
    );
    other
}
