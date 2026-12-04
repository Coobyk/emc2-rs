# Install Emc²

[Back to the README](../README.md#guides)

The native Rust client is currently built and run from source. A manual
`workflow_dispatch` release workflow can build unsigned Linux, Windows and
macOS archives with `SHA256SUMS.txt`, and Settings → About offers a manual
Check for updates against GitHub releases, but installers, signing,
notarization, automatic updates and automatic release publication are not yet
available. Older Electron installers are historical artifacts and are not the
current client.

## Requirements

Install:

- Rust 1.99.1 with Cargo, rustfmt and clippy. The repository's
  `rust-toolchain.toml` pins this version.
- Git.
- Operating-system credential-store support for encrypted profiles. On Linux,
  use a working Secret Service keyring when available.

One installation route is:

```sh
rustup toolchain install 1.99.1 --profile minimal --component rustfmt --component clippy
```

Platform GUI or keyring dependencies can vary by distribution. If Cargo reports
a missing system package, install the package named by that error rather than
disabling a feature or weakening key protection.

## Build from source

```sh
git clone https://github.com/collection-of-things/emc2.git
cd emc2
cargo build --release -p emc2-app --locked
```

The executable is:

- Linux/macOS: `target/release/emc2`
- Windows: `target/release/emc2.exe`

You can also run a debug build directly:

```sh
cargo run -p emc2-app --locked
```

## First launch and profiles

Without a profile argument, Emc² opens a synthetic in-memory demo dataset. This
prevents accidental access to a saved mailbox during development or evaluation.
To use a real local profile, choose it explicitly:

```sh
target/release/emc2 --profile default
```

For a test or temporary profile, use a private empty directory instead:

```sh
profile_dir=$(mktemp -d)
chmod 700 "$profile_dir"
target/release/emc2 --profile "$profile_dir"
```

`--profile default` uses the native app-data location. `MAIL_DATA_DIR` can
select the same profile path for controlled launches. Treat `MAIL_DATA_KEY` as
a secret test override; do not place it in shell history, files, screenshots or
reports.

The first real profile launch creates encrypted storage in that profile. Do not
copy another person's profile or keys. Read [local storage](storage-and-backups.md)
before moving a legacy Electron profile or testing the Linux local-key fallback.

## Accounts

Connect accounts inside the app only when you intend to use that mailbox.
Google OAuth client configuration is read from encrypted configuration or the
process environment; `EMC2_GOOGLE_CLIENT_ID` and
`EMC2_GOOGLE_CLIENT_SECRET` are preferred over legacy unprefixed names. See
[accounts](accounts.md) for provider concepts, remembering that interface
references written for the removed Electron shell may need reinterpretation in
the native client.

## Updating

There is no Rust automatic updater. Settings → About offers a manual Check for
updates that queries GitHub releases and verifies the matching archive against
the release `SHA256SUMS.txt`; downloading and installing the archive stays
manual. To update a source installation, fetch the intended revision, verify
it, rebuild and keep the prior executable until the new one passes the
[installed smoke recipe](installed-smoke.md). Do not run two copies against the
same profile. Quit the existing app before replacing the executable.

## Uninstall and data

Deleting the executable does not delete mail data. Encrypted profile data stays
in the selected profile directory until you remove it deliberately. Never
remove a profile as part of a smoke test unless you created that directory for
the test and verified it contains no pre-existing data.
