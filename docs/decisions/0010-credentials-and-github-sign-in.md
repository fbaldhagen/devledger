# 0010. Credentials and GitHub sign-in

- Status: accepted
- Date: 2026-10-30

## Context

GitHub integration needs a way to authenticate. The spec requires that
credentials live in an operating-system facility, never in SQLite, ordinary
files, logs or command-line arguments, that permissions are least-privilege
(read-only where possible), that network behaviour is understandable, and that
CI never needs live GitHub access.

## Decision

**Secrets have their own type.** `SecretToken` redacts itself in `Debug`, has
no `Display` or serialisation, wipes its memory when dropped (`zeroize`), and
is read only through an explicit `expose()`. Tokens are trimmed and empty ones
rejected.

**Storage.** `CredentialStore` is an application port. The Linux adapter uses
the freedesktop Secret Service (GNOME Keyring, KWallet, KeePassXC) through the
`keyring` crate in pure-Rust mode: no libdbus or libsecret to install, and it
builds on the minimum supported Rust. When no usable keyring exists,
`SessionStore` keeps the secret in memory only; the UI says so plainly. A
plaintext file fallback is deliberately absent. Non-secret state (the signed-in
login) is a normal preference, and a login without its token counts as signed
out.

**Sign-in.** Two routes share one verification path (`GET /user`, so a token is
only stored once GitHub accepts it):
- the OAuth *device flow* (no client secret and no local web server, which suits
  a desktop app). Polling honours the server's interval, `slow_down`, expiry,
  cancellation (noticed within half a second) and tolerates brief network
  trouble. It is tested with Tokio's paused clock, so timing is asserted
  exactly without waiting;
- a pasted *access token* (masked field), which also covers builds without a
  client id.

**Least privilege.** The client id is the public identifier of a GitHub App
(`DEVLEDGER_GITHUB_CLIENT_ID`, run time or build time). A GitHub App's
user-to-server tokens carry only the fine-grained, read-only permissions its
owner configured; a classic OAuth App cannot express "read private
repositories" without write access. The scope is configurable only for OAuth
Apps (`DEVLEDGER_GITHUB_SCOPE`).

**Transport safety.** HTTPS only (plain HTTP is accepted solely for loopback,
used by tests); redirects are never followed, so a token cannot be forwarded to
another host; responses are size-capped; the verification address GitHub
returns must lie under the configured GitHub site before it is shown; request
timeouts; tokens and codes are never logged; errors carry no request data.

**Tests.** A small local HTTP server records every request, so tests assert
exactly what is sent where (the token goes only to the API, never to the
sign-in endpoints) without live GitHub. A real-keyring round trip is available
as an ignored test; it was run against GNOME Keyring in a private D-Bus
session, and a manual check confirmed the token is found by `secret-tool` and
appears nowhere in the database, config, cache or logs.

## Alternatives considered

- **libsecret via C bindings:** more mature but needs system headers and a C
  toolchain step; the pure-Rust client is sufficient and easier to package.
- **Encrypting tokens in SQLite:** moves the key problem into the app and
  contradicts "use the OS facility".
- **Classic OAuth App with the `repo` scope:** grants write access we do not need.
- **Web redirect flow:** needs a local listener and a client secret.

## Consequences

- Without a configured client id only token sign-in is offered, and the UI
  explains why.
- Signing out forgets the token locally; revoking it at GitHub is the person's
  choice (revocation needs the app's secret or a manual step).
- The token is not yet used for GitHub API calls; the repository inventory is
  the next slice.
- Resolver setting `incompatible-rust-versions = "fallback"` keeps new
  dependency versions within our minimum Rust version.
