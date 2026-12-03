# User journey verification map

Use this map to choose focused checks for a workflow change in the Rust-only
native client. It replaces the Electron/React/Node journey evidence map. Paths
beginning with `src/*.test.tsx`, `server/*.test.ts` or `desktop/*.test.ts`
referred to the removed implementation and are never current evidence.

Every path below exists in the Rust workspace. Unit tests inside a module run
with `cargo test -p <crate>`; integration files under `tests/` are Cargo test
targets. Run the exact affected test selection through the bounded commands in
[CONTRIBUTING.md](../CONTRIBUTING.md#bounded-local-verification), then the full
workspace checks when required.

## Coverage by journey

| Journey | Expected current behavior and failure branches | Focused synthetic coverage |
| --- | --- | --- |
| Native shell startup and scenes | The `emc2` binary starts in demo mode unless a profile is explicitly selected; registered scenes render at desktop and narrow sizes; `--list-scenes` exits headlessly before GPU/window setup. Profile errors must be visible rather than resetting data. | `crates/emc2-app/src/lib.rs`, `crates/emc2-app/src/backend.rs`; smoke: `cargo run -p emc2-app --locked -- --list-scenes` |
| Profile key and encrypted storage startup | A real profile opens `mail.sqlite` with an explicit test key or OS-backed protected key. Missing, malformed or conflicting key material fails closed; only a fresh Linux profile may use the visible `key.local` fallback. | `crates/emc2-store/src/key.rs`, `crates/emc2-store/tests/key_tests.rs`, `crates/emc2-store/tests/storage_safety_tests.rs`, `crates/emc2-app/src/backend.rs` |
| Legacy rename and Electron profile migration planning | The pre-rename move carries only documented entries, is idempotent and never overwrites. Electron profile inspection is read-only, classifies platform ciphertext and reports required external secrets instead of weakening or rewriting keys. | `crates/emc2-store/src/migration.rs`, `crates/emc2-store/src/electron_import.rs`, `crates/emc2-store/src/electron_safe_storage.rs`, `crates/emc2-store/tests/migration_tests.rs`, `crates/emc2-store/tests/electron_safe_storage_tests.rs` |
| Account connection | Invalid input is not saved or synced. Gmail OAuth stores a refresh token rather than a password, cancellation and account removal block late completions, and app-password IMAP remains password based. | `crates/emc2-app/src/backend.rs`, `crates/emc2-app/src/dialogs.rs`, `crates/emc2-app/src/settings/accounts.rs`, `crates/emc2-mail/src/provider.rs` |
| Provider sync and archive | Sync classifies mail while preserving local pins, snoozes, handled state and review state. Provider archive failures do not commit local archive state; local-only actions never call the provider. | `crates/emc2-mail/tests/mail_service.rs`, `crates/emc2-app/src/backend.rs`, `crates/emc2-store/tests/storage_safety_tests.rs` |
| Inbox categories, Teach and rules | Security, replies and correspondent protection follow the category contract; Gmail categories and user Teach rules take priority in the documented order. Rule conditions, exclusions, priority and digests remain stable. | `crates/emc2-core/src/inbox_tabs.rs`, `crates/emc2-core/src/rules.rs`, `crates/emc2-core/src/sorting.rs`, `crates/emc2-app/src/state.rs`, `crates/emc2-app/src/dialogs.rs`, `crates/emc2-app/src/settings/sorting.rs` |
| Search and saved views | Plain search, phrases, fields, exclusions, diacritic folding and the one-typo fallback keep exact-first semantics; invalid queries are reported. Saved-view definitions round trip without broadening after account removal. | `crates/emc2-core/src/search.rs`, `crates/emc2-store/tests/store_tests.rs`, `crates/emc2-app/src/state.rs` |
| Safe reading and formatted mail | Sender HTML is parsed into the bounded safe content model; active, malformed, credential and unsafe links are rejected. Quotes, entities, stylesheet bounds, conversations and missing references follow the shared contract. | `crates/emc2-core/src/content.rs`, `crates/emc2-app/src/reader.rs` |
| Privacy and remote images | Privacy redacts names, addresses and private image URLs; learned owner names and reveal scopes are bounded. Remote images admit only public HTTPS sources, start hidden in privacy mode and remain session-scoped when revealed. | `crates/emc2-core/src/privacy.rs`, `crates/emc2-core/src/types.rs`, `crates/emc2-mail/src/remote_image.rs`, `crates/emc2-app/src/state.rs`, `crates/emc2-app/src/settings/privacy.rs` |
| Unsubscribe | One-click and link destinations are parsed conservatively; private or invalid destinations are rejected before network access; privacy requires explicit destination reveal; mailto creates an unsent draft. | `crates/emc2-core/src/workspace.rs`, `crates/emc2-mail/src/unsubscribe.rs`, `crates/emc2-app/src/dialogs.rs` |
| Compose, drafts and recipients | Recipient/envelope validation happens before send. Drafts use checked revisions, templates and signatures preserve existing text, autocomplete ranks and deduplicates suggestions, and failed sends retain exact input. | `crates/emc2-app/src/compose.rs`, `crates/emc2-store/tests/store_tests.rs`, `crates/emc2-store/tests/storage_safety_tests.rs` |
| Outbox, undo send and scheduling | One outbox entry is bound to the exact source draft revision. Undo restores it before provider submission; due, missed, offline, unknown, restart, cancellation and reschedule states require review rather than automatic resend. Sent-copy warnings are successes and are never retried. | `crates/emc2-app/src/compose.rs`, `crates/emc2-app/src/backend.rs`, `crates/emc2-store/tests/store_tests.rs`, `crates/emc2-mail/tests/mail_service.rs` |
| Attachments | Stored uploads validate identity, chunking, holds and cleanup before use; backup restore rewrites bytes as fresh account-bound uploads; corrupt or missing bytes stop the operation. | `crates/emc2-store/src/attachments.rs`, `crates/emc2-store/tests/storage_safety_tests.rs`, `crates/emc2-store/tests/store_tests.rs`, `crates/emc2-app/src/compose.rs` |
| Today, projects and work sessions | Commitment/project validation is account-scoped and revision checked; history is retained; work sessions have one-way transitions and conflict rejection. Today, Projects and Calendar project the same authoritative store state. | `crates/emc2-core/src/workspace.rs`, `crates/emc2-store/tests/store_tests.rs`, `crates/emc2-app/src/workspace.rs` |
| Calendar | Event windows, all-day exclusive ends, local-time validation, reminders and work-session badges follow the local calendar contract. External calendar writes are not implied by local event display. | `crates/emc2-core/src/workspace.rs`, `crates/emc2-store/tests/store_tests.rs`, `crates/emc2-app/src/workspace.rs` |
| Contacts and imports | CSV/vCard parsing preserves valid names, rejects malformed or oversized input, previews without writing, enforces revision/cap/rename rules and writes only in one transaction. Recent recipients and saved contacts round trip. | `crates/emc2-core/src/workspace.rs`, `crates/emc2-store/tests/store_tests.rs`, `crates/emc2-app/src/workspace.rs`, `crates/emc2-app/src/compose.rs` |
| MCP authentication and scoped reads | MCP is off by default and loopback-only. Browser-origin requests are rejected, bearer tokens use constant-time comparison, the legacy/master token has no account access, and agent grants enforce exact tool/account scope. | `crates/emc2-mail/src/mcp.rs`, `crates/emc2-mail/src/mcp/state.rs`, `crates/emc2-mail/tests/mcp.rs`, `crates/emc2-app/src/settings/mcp.rs` |
| Agent proposals and reviewed actions | Reply/draft/archive/read proposals are exact-digest and current-conversation bound, consumed once, never sent directly and denied after revocation or source changes. | `crates/emc2-mail/tests/mcp.rs`, `crates/emc2-mail/tests/agent_work.rs`, `crates/emc2-store/tests/storage_safety_tests.rs`, `crates/emc2-app/src/workspace.rs` |
| Agent-created local work | `create_project` and `track_commitment` require explicit grants, account-scoped evidence and caller UUIDs; exact replay is idempotent while changed input or invalid evidence writes nothing. | `crates/emc2-mail/src/agent_work.rs`, `crates/emc2-mail/tests/agent_work.rs`, `crates/emc2-mail/tests/mcp.rs` |
| Handled mail and assistant inbox rules | Handled state is local, owned, bounded, reversible and refuses archived mail. Assistant rules are scoped, correspondent-safe and re-sort cached mail after writes. | `crates/emc2-mail/tests/mcp.rs`, `crates/emc2-core/src/rules.rs`, `crates/emc2-app/src/state.rs` |
| Shell navigation and interaction | Sidebar order/counts, modal Settings, command palette, search debounce/history, shortcuts, F6 region cycling, text scale and responsive layouts follow the native shell contract without duplicate history entries. | `crates/emc2-app/src/state.rs`, `crates/emc2-app/src/shell.rs`, `crates/emc2-app/src/dialogs.rs`, `crates/emc2-app/src/settings/mod.rs`, `crates/emc2-app/src/theme.rs`, `crates/emc2-app/src/lib.rs` |
| Theme, density and icons | Theme presets, accent inheritance, material tokens, radii, text scaling, breakpoints, avatar colors and vector icon geometry match the native design contract. | `crates/emc2-app/src/theme.rs`, `crates/emc2-app/src/icons.rs` |
| Encrypted workspace backup | Passphrase backups use the dedicated backup format, checksum and account matching; exports never overwrite and restore merges without deleting existing records. The current settings UI intentionally does not expose a callable export until passphrase collection is wired. | `crates/emc2-store/src/backup.rs`, `crates/emc2-store/tests/store_tests.rs`, `crates/emc2-store/tests/storage_safety_tests.rs`, `crates/emc2-app/src/settings/backup.rs`, `crates/emc2-app/src/backend.rs` |

## Choose checks for a change

1. Identify every row whose behavior or contract changes.
2. Run the narrowest real Rust test target or module test that proves the
   branch, then the crate-level tests affected by shared types.
3. Run the full workspace lane for changes to shared types, storage contracts,
   provider behavior, MCP authorization or shell navigation:
   `cargo fmt --all -- --check`, `cargo check --workspace --all-targets
   --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
   `cargo test --workspace --locked`, and `cargo run -p emc2-app --locked --
   --list-scenes`.
4. Use [the installed smoke recipe](installed-smoke.md) when the exact binary,
   startup, window behavior, key storage or normal exit is part of the claim.

## Record acceptance at the tested layer

- **Synthetic:** temporary encrypted stores, fake transports, local MCP HTTP
  fixtures and Rune scene/unit tests. These never prove real provider delivery.
- **Installed:** the identified native binary passes isolated-profile startup,
  the relevant UI journey and normal exit on that OS.
- **Real account:** separately authorized steps pass against the intended saved
  account. A successful read proves only that read, not sync, mutation or send.

Mark each row PASS, FAIL, BLOCKED or UNRUN at each layer. Record evidence and
the exact gap. Never convert source inspection, process launch or historical
Electron receipts into current Rust workflow acceptance.
