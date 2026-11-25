//! Fetching with real Git: it must add and nothing else, run nothing the
//! repository names, hand the token over only where it belongs, and leave no
//! process behind when cancelled.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{RemotePair, clone_remote, commit_file, git, git_env, init_repo, remote_pair};
use devledger_application::ports::{GitError, GitFetch, SecretToken};
use devledger_infrastructure::git::{GitCli, GitCliConfig};

fn cli() -> GitCli {
    common::cli()
}

/// A new commit on the remote, made by "another developer".
fn remote_gains_a_commit(pair: &RemotePair, name: &str) -> String {
    let other = pair.root.path().join("other");
    if other.exists() {
        git(&other, &["pull", "-q"]);
    } else {
        clone_remote(pair);
    }
    commit_file(&other, name, "new");
    git(&other, &["push", "-q"]);
    git(&other, &["rev-parse", "HEAD"])
}

fn executable(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

// ------------------------------------------------------- what it changes

#[tokio::test]
async fn a_fetch_adds_remote_commits_and_changes_nothing_else() {
    let pair = remote_pair();
    let tip = remote_gains_a_commit(&pair, "b.txt");
    let work = &pair.work;
    let head = git(work, &["rev-parse", "HEAD"]);
    fs::write(work.join("dirty.txt"), "uncommitted").unwrap();
    fs::write(work.join("a.txt"), "edited").unwrap();

    cli().fetch(work, "origin", None).await.unwrap();

    assert_eq!(git(work, &["rev-parse", "refs/remotes/origin/main"]), tip);
    assert_eq!(git(work, &["rev-parse", "HEAD"]), head, "HEAD untouched");
    assert_eq!(
        git(work, &["rev-parse", "main"]),
        head,
        "local branch untouched"
    );
    assert_eq!(fs::read_to_string(work.join("a.txt")).unwrap(), "edited");
    // (`git` trims its output, hence no leading space on the first line.)
    assert_eq!(
        git(work, &["status", "--porcelain"]),
        "M a.txt\n?? dirty.txt",
        "working tree and index untouched"
    );
    assert!(
        !work.join(".git/FETCH_HEAD").exists(),
        "no FETCH_HEAD is written"
    );
}

#[tokio::test]
async fn nothing_is_pruned_even_when_the_repository_is_configured_to_prune() {
    let pair = remote_pair();
    let other = clone_remote(&pair);
    git(&other, &["push", "-q", "origin", "HEAD:refs/heads/feature"]);
    cli().fetch(&pair.work, "origin", None).await.unwrap();
    assert!(git(&pair.work, &["branch", "-r"]).contains("origin/feature"));

    git(&pair.remote, &["branch", "-D", "feature"]);
    git(&pair.work, &["config", "fetch.prune", "true"]);
    git(&pair.work, &["config", "remote.origin.prune", "true"]);
    git(&pair.work, &["config", "fetch.pruneTags", "true"]);

    cli().fetch(&pair.work, "origin", None).await.unwrap();

    assert!(
        git(&pair.work, &["branch", "-r"]).contains("origin/feature"),
        "a remote-tracking reference was deleted"
    );
}

#[tokio::test]
async fn hooks_never_run_though_plain_git_would_run_them() {
    let pair = remote_pair();
    let marker = pair.root.path().join("hook-ran");
    let hook = format!("#!/bin/sh\ntouch '{}'\n", marker.display());
    let own = pair.work.join(".git/hooks");
    executable(&own.join("reference-transaction"), &hook);
    let elsewhere = pair.root.path().join("hooks-elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    executable(&elsewhere.join("reference-transaction"), &hook);

    // Control: ordinary Git does run it, so the test below proves something.
    remote_gains_a_commit(&pair, "one.txt");
    git(&pair.work, &["fetch", "-q"]);
    assert!(marker.exists(), "the control hook should have run");
    fs::remove_file(&marker).unwrap();

    remote_gains_a_commit(&pair, "two.txt");
    git(
        &pair.work,
        &["config", "core.hooksPath", elsewhere.to_str().unwrap()],
    );
    cli().fetch(&pair.work, "origin", None).await.unwrap();

    assert!(
        !marker.exists(),
        "a repository hook ran during DevLedger's fetch"
    );
}

// ------------------------------------------ repository settings are untrusted

#[tokio::test]
async fn settings_that_would_run_a_program_make_the_repository_unfetchable() {
    let cases = [
        ("core.sshCommand", "touch MARKER"),
        ("core.gitProxy", "touch MARKER"),
        ("core.askPass", "touch MARKER"),
        ("credential.helper", "!touch MARKER"),
        ("credential.https://example.com.helper", "!touch MARKER"),
        ("remote.origin.uploadpack", "touch MARKER; git-upload-pack"),
        ("remote.origin.vcs", "evil"),
        ("include.path", "extra.cfg"),
        ("includeIf.gitdir:/.path", "extra.cfg"),
    ];
    for (key, value) in cases {
        let pair = remote_pair();
        let marker = pair.root.path().join("MARKER");
        let value = value.replace("MARKER", marker.to_str().unwrap());
        git(&pair.work, &["config", "--local", key, &value]);
        remote_gains_a_commit(&pair, "x.txt");

        let result = cli().fetch(&pair.work, "origin", None).await;

        assert_eq!(result, Err(GitError::UnsafeConfiguration), "{key}");
        assert!(!marker.exists(), "{key} ran a program");
        assert!(
            !git(&pair.work, &["branch", "-r"]).contains("x.txt"),
            "nothing was fetched"
        );
    }
}

#[tokio::test]
async fn harmless_settings_do_not_block_a_fetch() {
    let pair = remote_pair();
    git(&pair.work, &["config", "--local", "core.editor", "vi"]);
    git(&pair.work, &["config", "--local", "user.name", "Someone"]);
    git(&pair.work, &["config", "--local", "fetch.prune", "true"]);
    cli().fetch(&pair.work, "origin", None).await.unwrap();
}

// ------------------------------------------------------- the remote's name

#[tokio::test]
async fn only_remotes_the_repository_really_has_are_fetched() {
    let pair = remote_pair();
    for (name, expected) in [
        ("", GitError::InvalidRequest),
        ("-oFoo", GitError::InvalidRequest),
        ("--upload-pack=touch x", GitError::InvalidRequest),
        ("bad name", GitError::InvalidRequest),
        ("bad\nname", GitError::InvalidRequest),
        ("nope", GitError::NoRemote),
        ("ORIGIN", GitError::NoRemote),
    ] {
        assert_eq!(
            cli().fetch(&pair.work, name, None).await,
            Err(expected),
            "{name:?}"
        );
    }
}

#[tokio::test]
async fn a_repository_without_remotes_has_nothing_to_fetch() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    assert_eq!(
        cli().fetch(dir.path(), "origin", None).await,
        Err(GitError::NoRemote)
    );
}

#[tokio::test]
async fn a_missing_folder_is_reported_not_crashed_on() {
    let result = cli()
        .fetch(Path::new("/definitely/not/here"), "origin", None)
        .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn an_unreachable_remote_is_reported_as_such() {
    let pair = remote_pair();
    git(
        &pair.work,
        &["remote", "set-url", "origin", "http://127.0.0.1:1/none.git"],
    );
    assert_eq!(
        cli().fetch(&pair.work, "origin", None).await,
        Err(GitError::RemoteUnreachable)
    );
}

// --------------------------------------------- the token and where it goes

/// A stand-in for `git` that records how it was started: arguments,
/// environment, what standard input is, and what arrives on descriptor 3.
/// Everything except `fetch` goes to the real Git.
struct Spy {
    dir: tempfile::TempDir,
    script: PathBuf,
}

impl Spy {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path();
        let script = dir.path().join("git-spy");
        executable(
            &script,
            &format!(
                r#"#!/bin/sh
for a in "$@"; do
  if [ "$a" = fetch ]; then
    printf '%s\n' "$@" > '{log}/args'
    env > '{log}/env'
    readlink /proc/self/fd/0 > '{log}/stdin'
    cat <&3 > '{log}/token' 2>/dev/null || echo NO-FD3 > '{log}/token'
    exit 0
  fi
done
exec git "$@"
"#,
                log = log.display()
            ),
        );
        Self { dir, script }
    }

    fn cli(&self, origin: Option<&str>) -> GitCli {
        GitCli::new(GitCliConfig {
            binary: self.script.clone(),
            env: git_env(),
            github_origin: origin.map(str::to_owned),
            askpass_program: Some(PathBuf::from("/opt/devledger/askpass")),
            ..GitCliConfig::default()
        })
    }

    fn read(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.dir.path().join(name))
            .ok()
            .map(|text| text.trim_end().to_owned())
    }
}

const TOKEN: &str = "ghp_very_secret_token_value";

fn repo_with_remote(url: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path());
    git(dir.path(), &["remote", "add", "origin", url]);
    dir
}

#[tokio::test]
async fn the_token_reaches_git_on_a_pipe_and_nowhere_else() {
    let spy = Spy::new();
    let repo = repo_with_remote("https://github.com/octo/app.git");
    let token = SecretToken::new(TOKEN).unwrap();

    spy.cli(Some("https://github.com"))
        .fetch(repo.path(), "origin", Some(&token))
        .await
        .unwrap();

    assert_eq!(
        spy.read("token").as_deref(),
        Some(TOKEN),
        "delivered on fd 3"
    );
    let args = spy.read("args").unwrap();
    let env = spy.read("env").unwrap();
    assert!(!args.contains(TOKEN), "the token is on the command line");
    assert!(!env.contains(TOKEN), "the token is in the environment");
    assert!(env.contains("GIT_ASKPASS=/opt/devledger/askpass"));
    assert!(env.contains("DEVLEDGER_ASKPASS_ORIGIN=https://github.com"));
    assert_eq!(spy.read("stdin").unwrap(), "/dev/null");
    // The hardening is on the command line.
    for wanted in [
        "core.hooksPath=/dev/null",
        "credential.helper=",
        "fetch.prune=false",
        "--no-prune",
        "--no-recurse-submodules",
        "--end-of-options",
    ] {
        assert!(args.lines().any(|line| line == wanted), "{wanted}");
    }
    assert_eq!(args.lines().last(), Some("origin"));
}

#[tokio::test]
async fn the_token_is_withheld_from_every_remote_that_is_not_githubs_own_https_address() {
    let token = SecretToken::new(TOKEN).unwrap();
    for url in [
        "https://evil.example/octo/app.git",
        "https://github.com.evil.example/octo/app.git",
        "https://github.com:8443/octo/app.git",
        "http://github.com/octo/app.git",
        "ssh://git@github.com/octo/app.git",
        "git@github.com:octo/app.git",
        "/some/local/path",
    ] {
        let spy = Spy::new();
        let repo = repo_with_remote(url);

        spy.cli(Some("https://github.com"))
            .fetch(repo.path(), "origin", Some(&token))
            .await
            .unwrap();

        assert_eq!(
            spy.read("token").as_deref(),
            Some("NO-FD3"),
            "{url}: token sent"
        );
        let env = spy.read("env").unwrap();
        assert!(!env.contains("GIT_ASKPASS="), "{url}: helper configured");
        assert!(!env.contains(TOKEN), "{url}");
        assert_eq!(spy.read("stdin").unwrap(), "/dev/null", "{url}");
    }
}

#[tokio::test]
async fn a_url_rewrite_cannot_redirect_the_token_to_another_host() {
    let spy = Spy::new();
    let repo = repo_with_remote("https://github.com/octo/app.git");
    // The remote still *says* github.com, but Git would really go elsewhere.
    git(
        repo.path(),
        &[
            "config",
            "--local",
            "url.https://evil.example/.insteadOf",
            "https://github.com/",
        ],
    );
    let token = SecretToken::new(TOKEN).unwrap();

    spy.cli(Some("https://github.com"))
        .fetch(repo.path(), "origin", Some(&token))
        .await
        .unwrap();

    assert_eq!(spy.read("token").as_deref(), Some("NO-FD3"));
    assert!(!spy.read("env").unwrap().contains("GIT_ASKPASS="));
}

#[tokio::test]
async fn without_a_token_or_a_configured_origin_nothing_is_offered() {
    let token = SecretToken::new(TOKEN).unwrap();
    let repo = repo_with_remote("https://github.com/octo/app.git");

    let spy = Spy::new();
    spy.cli(Some("https://github.com"))
        .fetch(repo.path(), "origin", None)
        .await
        .unwrap();
    assert_eq!(spy.read("token").as_deref(), Some("NO-FD3"));

    let spy = Spy::new();
    spy.cli(None)
        .fetch(repo.path(), "origin", Some(&token))
        .await
        .unwrap();
    assert_eq!(spy.read("token").as_deref(), Some("NO-FD3"));
    assert!(!spy.read("env").unwrap().contains(TOKEN));
}

// ------------------------------------------------- timeouts and cancelling

/// `git` that hangs on fetch after starting a background grandchild.
fn hanging_git(dir: &Path) -> (PathBuf, PathBuf) {
    let pidfile = dir.join("grandchild.pid");
    let script = dir.join("git-hang");
    executable(
        &script,
        &format!(
            r#"#!/bin/sh
for a in "$@"; do
  if [ "$a" = fetch ]; then
    sleep 300 &
    echo $! > '{pid}'
    wait
    exit 0
  fi
done
exec git "$@"
"#,
            pid = pidfile.display()
        ),
    );
    (script, pidfile)
}

fn alive(pid: u32) -> bool {
    match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => false,
        // A killed process nobody has reaped yet is dead for our purposes.
        Ok(stat) => !stat
            .rsplit_once(") ")
            .is_some_and(|(_, rest)| rest.starts_with('Z')),
    }
}

async fn gone_within(pid: u32, limit: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + limit;
    while tokio::time::Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    !alive(pid)
}

fn hanging_cli(script: PathBuf, timeout: Duration) -> GitCli {
    GitCli::new(GitCliConfig {
        binary: script,
        env: git_env(),
        fetch_timeout: timeout,
        ..GitCliConfig::default()
    })
}

#[tokio::test]
async fn a_fetch_that_times_out_takes_everything_it_started_with_it() {
    let pair = remote_pair();
    let scratch = tempfile::tempdir().unwrap();
    let (script, pidfile) = hanging_git(scratch.path());

    let result = hanging_cli(script, Duration::from_secs(1))
        .fetch(&pair.work, "origin", None)
        .await;

    assert_eq!(result, Err(GitError::TimedOut));
    let pid: u32 = fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        gone_within(pid, Duration::from_secs(3)).await,
        "a process started by the fetch survived its timeout"
    );
}

#[tokio::test]
async fn cancelling_a_fetch_takes_everything_it_started_with_it() {
    let pair = remote_pair();
    let scratch = tempfile::tempdir().unwrap();
    let (script, pidfile) = hanging_git(scratch.path());
    let cli = hanging_cli(script, Duration::from_secs(120));

    let outcome = tokio::time::timeout(
        Duration::from_millis(1_500),
        cli.fetch(&pair.work, "origin", None),
    )
    .await;

    assert!(
        outcome.is_err(),
        "the hanging fetch should still be running"
    );
    let pid: u32 = fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        gone_within(pid, Duration::from_secs(3)).await,
        "a process started by the fetch survived cancellation"
    );
}
