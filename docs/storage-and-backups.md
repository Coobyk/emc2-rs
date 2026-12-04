# Local storage and backups

[Back to the README](../README.md#guides)

Understand where the native Rust client stores data, how it protects keys, and
what the encrypted backup implementation currently supports.

## Native profile storage

`emc2-store` uses `rusqlite` with a bundled SQLite build. A selected profile is
a directory containing `mail.sqlite` plus its key artifacts. Records in the
database are JSON values encrypted with AES-256-GCM; the implementation retains
the Node/Electron wire layout (`iv || tag || ciphertext`, base64 encoded) for
compatibility. SQLite uses WAL mode and synchronous `FULL` writes. Attachment
bytes are encrypted in bounded chunks.

The application does not open a saved mailbox by default. `emc2` starts with a
synthetic in-memory demo unless you pass `--profile` or set `MAIL_DATA_DIR`.
`--profile default` selects the platform's native local data directory for
Emc². A custom profile path is the safer choice for tests.

## Data-key protection

Desktop startup resolves the data key in this order:

1. `MAIL_DATA_KEY`, when present, as a canonical base64 encoding of exactly 32
   bytes. This is a controlled test override and remains a secret.
2. `key.protected`, wrapped by the OS credential store through the Rust
   `keyring` backend. Version 2 keyring payloads name a fresh random wrapping
   credential and never write the mail data key directly.
3. For a fresh profile with an available OS credential store, a new protected
   key is created after readback verification.

Existing protected profiles fail closed when the OS credential store or key is
unavailable. Startup never rewrites, replaces or bypasses `key.protected`.
`key.current.json` records the active protected-key digest so orphaned or
inconsistent state is detected.

On Linux only, when OS-backed encryption is unavailable and the profile is
fresh or already uses the fallback, the data key may be stored in `key.local`
with mode `0600`. The database remains encrypted, but protection is only file
permissions. The native shell shows a persistent warning in this state. An
existing `key.protected` is never replaced or bypassed. See
[ADR 0027](adr/0027-linux-local-key-fallback.md).

Do not commit, print or attach key files, `MAIL_DATA_KEY`, OS credential
entries, `settings.env`, database files or unencrypted profile copies.

## Legacy profile movement and Electron import planning

`crates/emc2-store/src/migration.rs` preserves the one-time pre-rename move of
`mail`, `settings.env` and `Local State` from Aggregate Mail to Emc². It uses
the `.renamed-to-emc2` marker, never overwrites existing target entries and
leaves unrelated legacy entries behind.

`crates/emc2-store/src/electron_import.rs` and
`crates/emc2-store/src/electron_safe_storage.rs` implement read-only inspection
and import planning for copied Electron profiles. They understand the documented
Windows v10 AES-GCM/DPAPI shape, macOS v10 CBC key derivation and Linux v11 CBC
secret-store formats, plus the weak Linux local-key artifact. The planner:

- validates file shape, ciphertext layout and key-artifact relationships;
- reports which original OS-bound master secret or backend input is required;
- detects conflicting, malformed, symlinked or unsupported artifacts;
- never opens a maintainer's real credential store in tests;
- never rewrites, repairs or weakens source Electron artifacts.

A copied profile is not enough when its key is bound to the original user,
Keychain, DPAPI context, libsecret or KWallet backend. Without that external
secret, import is blocked by design. Planning support is not proof of completed
migration for every legacy profile.

## Settings and credentials

Current account, provider, MCP, rule, contact and workspace records live in the
encrypted store. `settings.env` is legacy data carried for migration; the Rust
desktop does not use it as its normal unencrypted settings file. Environment
variables still affect only explicitly documented startup or provider behavior,
and secret values must not be written to the repository or logs.

## Encrypted workspace backups

`crates/emc2-store/src/backup.rs` implements a passphrase-based backup format.
A passphrase must be 12 to 1024 characters. The file uses scrypt and AES-256-GCM,
a format checksum and a 128 MiB encoded-size limit. It is independent of the
computer's protected database key.

Backups can contain local commitments, projects, decisions, Teach rules,
drafts, templates, signatures, proposal history and workspace mail state. They
exclude account credentials, OAuth tokens, agent/provider keys, MCP secrets and
cached provider mail bodies. Draft attachments are exported as encrypted backup
content and restored as fresh account-bound uploads.

Restore is preview-first: counts and missing accounts are reported, exactly one
matching connected account is required for required mail state, existing record
IDs and active local state win, and merge does not send mail or mutate the
provider mailbox.

The store implements the passphrase format and the app backend carries
`ExportBackup`, `PreviewBackup` and `ImportBackup` commands. Settings →
Backup is wired end to end: export uses secure passphrase fields with a
confirmation and a reveal toggle and a native save-file dialog (existing files
are never overwritten); import uses a native open-file picker, a secure
passphrase field, a preview step that reports created/app-version counts,
added and skipped record counts, missing accounts and a truncated SHA-256
digest, then a token- and digest-bound confirmed merge with a `0600`
export-file permission, the 128 MiB read limit and a SHA-256 re-check before
merge. Passphrases are cleared after export and after a confirmed import and
are never stored. Synthetic tests cover the format, the backend flow and the
Settings UI command construction.

Remaining limitations: backups are manual only — there is no scheduling or
automatic export — and the wired UI flow is verified with synthetic tests,
not an installed or real-account run.

## Backup and handling practice

- Copy a profile only while the app is fully quit, and preserve key artifacts
  with the database. Copying `mail.sqlite` alone is not a usable protected
  backup.
- Never weaken encryption to make a copy open.
- Keep test profiles temporary, private and synthetic.
- A backup is not a provider mailbox backup and does not replace provider-side
  recovery.
