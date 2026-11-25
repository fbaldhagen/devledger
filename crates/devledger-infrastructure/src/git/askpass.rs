//! DevLedger acting as Git's `GIT_ASKPASS` helper, so that a token can reach
//! Git without ever being on a command line, in a file, or in an environment
//! variable that outlives the fetch.
//!
//! How it fits together (see ADR 0012):
//!
//! 1. The fetch runs Git under a three-line `sh` wrapper whose standard input
//!    is a pipe carrying the token; the wrapper moves that pipe to file
//!    descriptor 3, points standard input at `/dev/null`, and `exec`s Git.
//! 2. Git is told `GIT_ASKPASS=<this program>`. When Git needs a credential
//!    it runs this program with the prompt as its argument.
//! 3. This program, started first thing in `main`, answers the prompt and
//!    exits before any GTK or logging setup, so it never writes anything
//!    else.
//!
//! The helper only ever answers for the one origin it was started for, so a
//! repository that redirects Git to another host gets nothing.

use std::io::Write as _;
use std::process::ExitCode;

/// Environment variable that switches the program into helper mode. Its value
/// is the only origin (`https://host[:port]`) the helper will answer for.
pub const ASKPASS_ORIGIN_ENV: &str = "DEVLEDGER_ASKPASS_ORIGIN";

/// The user name sent with a token. GitHub ignores it for token
/// authentication; this is the conventional neutral value.
const USERNAME: &str = "x-access-token";

/// File descriptor the wrapper leaves the token pipe on.
pub(super) const TOKEN_FD_PATH: &str = "/proc/self/fd/3";

/// Runs the helper when asked to; returns `None` for a normal start.
///
/// Call before anything else in `main`.
#[must_use]
pub fn run_if_requested() -> Option<ExitCode> {
    let origin = std::env::var(ASKPASS_ORIGIN_ENV).ok()?;
    let prompt = std::env::args().nth(1).unwrap_or_default();
    let answer = answer(&prompt, &origin, || {
        std::fs::read_to_string(TOKEN_FD_PATH).ok()
    });
    Some(match answer {
        Some(text) => {
            let mut stdout = std::io::stdout().lock();
            if writeln!(stdout, "{text}")
                .and_then(|()| stdout.flush())
                .is_ok()
            {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        // No answer: Git treats this as "no credential" and fails cleanly.
        None => ExitCode::FAILURE,
    })
}

/// What to reply to one of Git's prompts, or `None` to refuse.
///
/// `read_token` is only called for a password prompt for the right origin.
pub(super) fn answer(
    prompt: &str,
    allowed_origin: &str,
    read_token: impl FnOnce() -> Option<String>,
) -> Option<String> {
    let asked_for = origin_in_prompt(prompt)?;
    if !asked_for.eq_ignore_ascii_case(allowed_origin.trim_end_matches('/')) {
        return None;
    }
    if prompt.starts_with("Username") {
        Some(USERNAME.to_owned())
    } else if prompt.starts_with("Password") {
        let token = read_token()?;
        let token = token.trim();
        (!token.is_empty()).then(|| token.to_owned())
    } else {
        None
    }
}

/// The `scheme://host[:port]` named in a prompt such as
/// `Password for 'https://user@github.com/path': `.
fn origin_in_prompt(prompt: &str) -> Option<String> {
    let quoted = prompt.split('\'').nth(1)?;
    origin_of(quoted)
}

/// The `scheme://host[:port]` of a URL, without user-info or path. `None`
/// for anything that is not an http(s) URL.
pub(super) fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")) {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    // User-info ends at the last `@`: `a@b@host` is user `a@b`.
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if host.is_empty() || host.contains(char::is_whitespace) {
        return None;
    }
    Some(format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        host.to_ascii_lowercase()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://github.com";

    #[allow(clippy::unnecessary_wraps)] // it stands in for a fallible reader
    fn token() -> Option<String> {
        Some("ghp_secret\n".to_owned())
    }

    #[test]
    fn it_answers_both_prompts_for_the_right_origin() {
        assert_eq!(
            answer("Username for 'https://github.com': ", ORIGIN, token).as_deref(),
            Some("x-access-token")
        );
        assert_eq!(
            answer(
                "Password for 'https://x-access-token@github.com': ",
                ORIGIN,
                token
            )
            .as_deref(),
            Some("ghp_secret"),
            "trailing newline trimmed"
        );
    }

    #[test]
    fn it_refuses_every_other_origin_and_never_reads_the_token_for_them() {
        for prompt in [
            "Password for 'https://evil.example': ",
            "Password for 'https://github.com.evil.example': ",
            "Password for 'https://evil.example@github.com.evil.example': ",
            "Password for 'http://github.com': ",
            "Password for 'https://github.com:8443': ",
            "Password for 'ssh://github.com': ",
            "Password for 'github.com': ",
            "Password: ",
            "",
        ] {
            let answer = answer(prompt, ORIGIN, || panic!("token read for {prompt:?}"));
            assert_eq!(answer, None, "{prompt:?}");
        }
    }

    #[test]
    fn user_info_cannot_smuggle_another_host_past_the_check() {
        // The host here is evil.example, whatever the user-info says.
        assert_eq!(
            origin_of("https://github.com@evil.example/x").as_deref(),
            Some("https://evil.example")
        );
        assert_eq!(
            origin_of("https://a@b@github.com/x").as_deref(),
            Some("https://github.com")
        );
    }

    #[test]
    fn origins_ignore_case_path_and_user_info_and_reject_other_schemes() {
        assert_eq!(
            origin_of("HTTPS://x:y@GitHub.COM:443/o/r.git?q#f").as_deref(),
            Some("https://github.com:443")
        );
        for bad in [
            "",
            "github.com",
            "ssh://git@github.com/o/r",
            "file:///x",
            "https://",
        ] {
            assert_eq!(origin_of(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn other_prompts_and_missing_or_blank_tokens_get_no_answer() {
        assert_eq!(
            answer("Passphrase for 'https://github.com': ", ORIGIN, token),
            None
        );
        assert_eq!(
            answer("Password for 'https://github.com': ", ORIGIN, || None),
            None
        );
        assert_eq!(
            answer("Password for 'https://github.com': ", ORIGIN, || Some(
                "  \n".to_owned()
            )),
            None
        );
    }

    #[test]
    fn a_configured_origin_may_have_a_trailing_slash() {
        assert_eq!(
            answer(
                "Username for 'https://github.com': ",
                "https://github.com/",
                token
            )
            .as_deref(),
            Some("x-access-token")
        );
    }
}
