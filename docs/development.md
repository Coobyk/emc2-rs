# Build and verify Emc²

[Back to the README](../README.md#guides)

Run source commands from the repository root. CONTRIBUTING.md is the authority
for coordination, required checks and pull requests. The desktop application is
a Rust-only native client; there is no Electron, React, Vite, Express or Node
application runtime in this checkout.

## Workspace

The desktop is a Cargo workspace pinned to Rust 1.99.1 by
`rust-toolchain.toml`:

| Path | Responsibility |
| --- | --- |
| `crates/emc2-core` | Mail and workspace domain types, safe formatted content, privacy, search, inbox tabs and sorting |
| `crates/emc2-store` | AES-256-GCM encrypted SQLite storage, key protection, backups, maintenance and legacy migration support |
| `crates/emc2-mail` | IMAP/SMTP/Gmail access, mail actions, MIME parsing, remote-image and unsubscribe guards, AI sorting, agent proposals and loopback MCP |
| `crates/emc2-app` | Native Rune desktop shell and the `emc2` binary |
| `crates/emc2-app/assets` | Native application icon assets |

Install the pinned toolchain once, with the components used by CI:

```sh
rustup toolchain install 1.99.1 --profile minimal --component rustfmt --component clippy
```

`rustup` selects the pinned toolchain automatically in this repository. Update
the lockfile only through Cargo and commit the resulting `Cargo.lock` with the
dependency change.

## Run the app

From the repository root:

```sh
cargo run -p emc2-app --locked
```

The safe default is a synthetic in-memory demo profile. It does not open a
saved mailbox. To open an encrypted local profile explicitly, pass `--profile`
or set `MAIL_DATA_DIR`:

```sh
cargo run -p emc2-app --locked -- --profile /path/to/isolated-profile
cargo run -p emc2-app --locked -- --profile default
```

`--profile default` uses the native app-data profile directory. Use an isolated
temporary directory for tests. `MAIL_DATA_KEY` accepts a canonical base64
32-byte key for controlled test profiles; treat it as a secret and never write
it to files, logs, commits or issue reports. Without that explicit key, desktop
profile startup uses the OS credential store, with only the narrow Linux
local-file fallback described in [local storage](storage-and-backups.md).

For a release-mode executable:

```sh
cargo build --release -p emc2-app --locked
```

The binary is `target/release/emc2` (`target/release/emc2.exe` on Windows).
There is no published installer or automatic updater for the Rust client yet.

## Verify

Run the active workspace checks before claiming a code change:

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run -p emc2-app --locked -- --list-scenes
```

On a shared Linux host, run these through the bounded wrapper required by
[CONTRIBUTING.md](../CONTRIBUTING.md#bounded-local-verification). Do not use a
Node heap limit or a bare timeout as a substitute for containment.

`--list-scenes` prints the registered Rune scene names and exits before window
or GPU setup. It is a useful headless smoke check, but it does not prove
rendering, storage, provider sync, MCP or delivery. For installed-binary
acceptance use the [installed smoke recipe](installed-smoke.md); for workflow
coverage use the [journey map](user-journeys.md).

Before pushing, check commit author and trailer privacy with:

```sh
bun scripts/check-commit-emails.mjs origin/main..HEAD
```

Bun is retained for repository scripts such as this check and the independent
website tests; it is not an application runtime.

## CI

[CI](../.github/workflows/ci.yml) is the consolidated Rust workflow for the
workspace. It is pull-request feedback, not a release or packaging lane. The
Electron nightly and installer workflows were removed with the Electron stack,
and no automated Rust installer publishing workflow exists yet.

Repository Actions enablement, required checks and merge protections are hosting
settings. Do not fabricate passing checks or bypass protections when workflow
lanes change.

## Contributing and releasing

See [CONTRIBUTING.md](../CONTRIBUTING.md) for coordination, bounded local
verification, commit privacy and pull-request requirements. A Rust packaging,
signing, updater or release workflow requires separate explicit scope; do not
rely on superseded Electron release procedures.
