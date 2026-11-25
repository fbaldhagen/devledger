//! End to end: a fetch over HTTP that demands the token, with real Git, the
//! real adapter, and the real `devledger` program acting as `GIT_ASKPASS`.
//! (The server is `git http-backend` behind a few lines of Python.)

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use devledger_application::ports::{GitError, GitFetch, SecretToken};
use devledger_infrastructure::git::{GitCli, GitCliConfig};
use tokio::io::AsyncWriteExt as _;

const TOKEN: &str = "ghp_end_to_end_token";

fn isolated_env() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    [
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_AUTHOR_NAME", "Test"),
        ("GIT_AUTHOR_EMAIL", "t@example.invalid"),
        ("GIT_COMMITTER_NAME", "Test"),
        ("GIT_COMMITTER_EMAIL", "t@example.invalid"),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v.into()))
    .collect()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(args).env_clear();
    command.env("PATH", std::env::var_os("PATH").unwrap());
    for (key, value) in isolated_env() {
        command.env(key, value);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn backend() -> Option<PathBuf> {
    let output = Command::new("git").arg("--exec-path").output().ok()?;
    let path =
        PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()).join("git-http-backend");
    path.exists().then_some(path)
}

/// A server, a repository on it, and a working clone that points at it.
struct Setup {
    _scratch: tempfile::TempDir,
    server: std::process::Child,
    log: PathBuf,
    bare: PathBuf,
    work: PathBuf,
    origin: String,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn setup() -> Option<Setup> {
    let backend = backend()?;
    let python = Command::new("python3").arg("--version").output().ok()?;
    if !python.status.success() {
        return None;
    }
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("srv");
    let bare = root.join("octo/app.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare"]);
    git(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);

    // Seed the repository through a plain file path.
    let seed = scratch.path().join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "-q"]);
    git(&seed, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    std::fs::write(seed.join("a.txt"), "one").unwrap();
    git(&seed, &["add", "a.txt"]);
    git(&seed, &["commit", "-q", "-m", "one"]);
    git(&seed, &["push", "-q", bare.to_str().unwrap(), "main"]);

    let log = scratch.path().join("requests.log");
    let mut server = Command::new("python3")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/git_http_server.py"))
        .args([root.to_str().unwrap(), TOKEN, backend.to_str().unwrap()])
        .arg(&log)
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut port = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(server.stdout.take().unwrap()),
        &mut port,
    )
    .ok()?;
    let origin = format!("http://127.0.0.1:{}", port.trim());

    // The working clone: cloned from the file path, then pointed at the server.
    let work = scratch.path().join("work");
    git(
        scratch.path(),
        &["clone", "-q", bare.to_str().unwrap(), "work"],
    );
    git(
        &work,
        &[
            "remote",
            "set-url",
            "origin",
            &format!("{origin}/octo/app.git"),
        ],
    );
    Some(Setup {
        _scratch: scratch,
        server,
        log,
        bare,
        work,
        origin,
    })
}

impl Setup {
    /// The remote gains a commit; returns its id.
    fn gains_a_commit(&self, name: &str) -> String {
        let seed = self.work.parent().unwrap().join("seed");
        std::fs::write(seed.join(name), "x").unwrap();
        git(&seed, &["add", name]);
        git(&seed, &["commit", "-q", "-m", name]);
        git(&seed, &["push", "-q", self.bare.to_str().unwrap(), "main"]);
        git(&seed, &["rev-parse", "HEAD"])
    }

    fn cli(&self) -> GitCli {
        GitCli::new(GitCliConfig {
            env: isolated_env(),
            github_origin: Some(self.origin.clone()),
            askpass_program: Some(PathBuf::from(env!("CARGO_BIN_EXE_devledger"))),
            fetch_timeout: Duration::from_secs(60),
            ..GitCliConfig::default()
        })
    }

    fn requests(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

macro_rules! need {
    ($setup:expr) => {
        match $setup {
            Some(setup) => setup,
            None => {
                eprintln!("SKIPPED: needs python3 and git http-backend");
                return;
            }
        }
    };
}

#[tokio::test]
async fn the_token_travels_through_the_real_helper_and_the_fetch_succeeds() {
    let setup = need!(setup());
    let tip = setup.gains_a_commit("b.txt");
    let token = SecretToken::new(TOKEN).unwrap();

    setup
        .cli()
        .fetch(&setup.work, "origin", Some(&token))
        .await
        .unwrap();

    assert_eq!(
        git(&setup.work, &["rev-parse", "refs/remotes/origin/main"]),
        tip
    );
    let requests = setup.requests();
    assert!(
        requests
            .iter()
            .any(|r| r.contains(" ok user=x-access-token")),
        "no authenticated request: {requests:?}"
    );
    // Git first asks without credentials, as it always does; nothing it sent
    // was ever rejected for carrying the wrong secret.
    assert!(
        !requests.iter().any(|r| r.contains(" denied ")),
        "{requests:?}"
    );
}

#[tokio::test]
async fn a_wrong_token_fails_cleanly_and_fetches_nothing() {
    let setup = need!(setup());
    let before = git(&setup.work, &["rev-parse", "refs/remotes/origin/main"]);
    setup.gains_a_commit("b.txt");
    let wrong = SecretToken::new("not-the-token").unwrap();

    let result = setup.cli().fetch(&setup.work, "origin", Some(&wrong)).await;

    assert_eq!(result, Err(GitError::AuthenticationFailed));
    assert_eq!(
        git(&setup.work, &["rev-parse", "refs/remotes/origin/main"]),
        before
    );
}

#[tokio::test]
async fn no_token_means_an_authentication_failure_not_a_hang_or_a_prompt() {
    let setup = need!(setup());
    setup.gains_a_commit("b.txt");

    let started = std::time::Instant::now();
    let result = setup.cli().fetch(&setup.work, "origin", None).await;

    assert_eq!(result, Err(GitError::AuthenticationFailed));
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(
        setup.requests().iter().all(|r| !r.contains(" ok ")),
        "nothing should have been authorised"
    );
}

// ------------------------------------------- the helper program on its own

/// Runs `devledger` as Git would, with the token on descriptor 3.
async fn ask(origin: &str, prompt: &str, token: &str) -> (bool, String, String) {
    let mut child = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(r#"exec 3<&0 0</dev/null; exec "$@""#)
        .arg("wrapper")
        .arg(env!("CARGO_BIN_EXE_devledger"))
        .arg(prompt)
        .env("DEVLEDGER_ASKPASS_ORIGIN", origin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(token.as_bytes()).await.unwrap();
    drop(stdin);
    let output = child.wait_with_output().await.unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[tokio::test]
async fn the_helper_answers_for_its_origin_and_says_nothing_else() {
    let (ok, out, err) = ask(
        "https://github.com",
        "Password for 'https://x-access-token@github.com': ",
        TOKEN,
    )
    .await;
    assert!(ok);
    assert_eq!(out, format!("{TOKEN}\n"));
    assert_eq!(err, "", "the helper must not write logs or banners");

    let (ok, out, _) = ask(
        "https://github.com",
        "Username for 'https://github.com': ",
        TOKEN,
    )
    .await;
    assert!(ok);
    assert_eq!(out, "x-access-token\n");
}

#[tokio::test]
async fn the_helper_refuses_other_origins_without_revealing_anything() {
    for prompt in [
        "Password for 'https://evil.example': ",
        "Password for 'https://github.com.evil.example': ",
        "Password for 'http://github.com': ",
        "Password: ",
    ] {
        let (ok, out, err) = ask("https://github.com", prompt, TOKEN).await;
        assert!(!ok, "{prompt}");
        assert!(!out.contains(TOKEN) && !err.contains(TOKEN), "{prompt}");
        assert_eq!(out, "", "{prompt}");
    }
}

#[tokio::test]
async fn the_normal_program_start_is_not_hijacked_by_a_stray_argument() {
    // Without the helper variable the binary must not behave as a helper. It
    // would start the GUI, so only check the guard: with the variable unset,
    // `--help`-like arguments never print a token. (The GUI cannot start
    // without a display here, which is fine: it must fail or exit, not answer.)
    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_devledger"))
        .arg("Password for 'https://github.com': ")
        .env_remove("DEVLEDGER_ASKPASS_ORIGIN")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("XDG_DATA_HOME", tempfile::tempdir().unwrap().path())
        .stdin(Stdio::null())
        .output();
    let output = tokio::time::timeout(Duration::from_secs(20), output)
        .await
        .expect("it should exit without a display")
        .unwrap();
    assert!(!String::from_utf8_lossy(&output.stdout).contains(TOKEN));
}
