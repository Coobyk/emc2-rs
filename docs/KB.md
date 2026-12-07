# Repository knowledge

This file records current facts about the Rust-only workspace. It is not a
test receipt. Commands and behavior described here still require fresh
verification for the revision and artifact being delivered.

## Current architecture

Emc² desktop is a native Rust/Rune application in a Cargo workspace pinned to
Rust 1.99.1 by `rust-toolchain.toml`. The Electron, React, TypeScript, Vite,
Express and bundled Node mail-service implementation has been removed. See
[ADR 0151](adr/0151-rust-only-native-client.md).

| Path | Current responsibility |
| --- | --- |
| `crates/emc2-core` | Pure domain types, formatted-mail sanitization, privacy, search, inbox tabs, rules, sorting and workspace models |
| `crates/emc2-store` | Wire-compatible AES-256-GCM encrypted SQLite persistence with `rusqlite`, OS keyring protection, attachments, backups, maintenance, legacy rename migration and Electron profile import planning |
| `crates/emc2-mail` | Gmail/IMAP/SMTP access, mail actions, MIME parsing, remote-image and unsubscribe network guards, Jev-compatible sorting, agent proposals/work and loopback MCP |
| `crates/emc2-app` | Native Rune shell, settings, workspace, composer and `emc2` binary |
| `crates/emc2-app/assets` | Native application icon assets |
| `android/` | Standalone Android client; it does not share or migrate desktop data |
| `website/` | Independent static marketing site with its own rules and scripts |

The `emc2` binary is defined by `crates/emc2-app`. Its default execution mode
is a synthetic in-memory demo profile. A real encrypted profile is opened only
through an explicit `--profile <path>`, `--profile default` or `MAIL_DATA_DIR`.
`MAIL_DATA_KEY` is a secret test override for a canonical base64 32-byte key.

## Active verification recipe

Use the commands in [development](development.md) and bound them on shared
Linux hosts as required by [CONTRIBUTING.md](../CONTRIBUTING.md#bounded-local-verification):

- `cargo fmt --all -- --check`
- `cargo check --workspace --all-targets --locked`
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo test --workspace --locked`
- `cargo run -p emc2-app --locked -- --list-scenes`

`--list-scenes` prints the registered scenes (`inbox`, `reader`, `compose`,
`today`, `calendar`, `settings`, `command-palette`, `privacy` and `light`) and
exits before window or GPU setup. It does not prove rendering, storage,
provider sync, MCP or delivery. Binary acceptance uses
[the native smoke recipe](installed-smoke.md); workflow selection uses
[the journey map](user-journeys.md).

[`.github/workflows/ci.yml`](../.github/workflows/ci.yml) is the consolidated
Rust CI workflow: formatting, `cargo check`, clippy, tests, the headless scene
listing and `cargo audit` run on Ubuntu, and a `windows-check` job runs
`cargo check --workspace --all-targets --locked` on `windows-latest` so Windows
resources such as `app.rc` and `assets/icon.ico` stay covered. The Electron
Node CI and nightly installer workflows were removed.
[`.github/workflows/release.yml`](../.github/workflows/release.yml) is a
manual `workflow_dispatch` release-archive builder for Linux x64, Windows x64
and macOS arm64 that emits `SHA256SUMS.txt`; its optional `publish` input can
create a draft GitHub release. Signing, notarization and automatic publishing
still do not exist; do not cite Electron packaging proof as current evidence.

Before pushing, commit author, committer and trailer privacy is checked with
`bun scripts/check-commit-emails.mjs origin/main..HEAD`. Bun is a repository
script runner only, not an application runtime. There are no `npm run dev`,
`npm test`, `tsx`, `vite`, `electron`, `check:desktop` or `scripts/emc2.mjs`
application commands in this checkout.

## Storage and profile facts

`MailStore` opens `mail.sqlite` directly inside the selected profile directory,
using WAL mode, synchronous `FULL` writes and a `records` table whose values
are AES-256-GCM encrypted JSON. The persisted byte layout is compatible with
the Electron-era Node implementation (`iv || tag || ciphertext`, base64).
Unknown JSON fields survive typed rewrites so conservative forward-compatible
records are not dropped. Attachment chunks are encrypted separately.

Production desktop key resolution is fail-closed:

- `MAIL_DATA_KEY` wins when present and is intended for controlled test
  profiles.
- Otherwise `key.protected` is wrapped by a fresh random key held in the OS
  credential store. Version 2 embeds the public wrapping-credential account ID;
  the mail key itself is never written directly.
- Existing protected databases never fall back to raw local files and are never
  reset or replaced when a key is unreadable.
- Only a fresh or already-fallback Linux profile may use `key.local` with mode
  `0600`, and the shell must show the persistent warning recorded in ADR 0027.

`crates/emc2-store/src/migration.rs` preserves the one-time Aggregate Mail to
Emc² move and `.renamed-to-emc2` marker. `electron_import.rs` and
`electron_safe_storage.rs` provide read-only copied-profile inspection and
planning for Windows v10/DPAPI, macOS v10 Keychain-derived, Linux v11
secret-store and Linux local-key formats. They report required external master
secrets and block conflicting or unsupported artifacts; copying files is not
proof of importability.

Backup implementation facts are in [storage and backups](storage-and-backups.md).
The passphrase format, restore logic and the app-backend export, preview and
import commands are implemented and tested, and Settings → Backup is wired
end to end: export uses secure passphrase fields with a confirmation and a
reveal toggle plus a save-file dialog; import uses an open-file picker, a
secure passphrase field, a two-step preview that reports counts, missing
accounts and a SHA-256 digest bound to a one-time token, and a separate
confirmed merge. Passphrases are never stored; the user re-enters them for
preview and import. Never use the database key as a backup passphrase
substitute.

## Mail behavior retained in Rust

These product facts have real Rust implementations and focused coverage, but
still require current test receipts before being claimed for a change:

- Inbox categories, Teach rules, correspondent protection and relevance use
  `emc2-core`'s sorting/rules modules. User rules outrank heuristic sorting.
- Custom themes are implemented in Rust. The library stores up to 32 validated
  themes locally; editing supports simple canvas/accent derivation or all 12
  dark/light palette fields, previews live, prevents duplicate names, imports
  strict Emc² version 1 JSON pasted text or files up to 64 KiB (file selection
  fills the review editor) and exports `*.emc2-theme.json`. Duplicating opens
  a review editor; deleting the active theme restores the Graphite fallback.
  Appearance control ordering and labels mirror the Electron Mode, Transparency,
  Viewport edges, Reading pane and Reader toolbar choices.
  Built-in and custom themes are presented in a preview radio grid with wrapping
  arrow/Home/End keyboard selection.
  Editing, duplication, export and deletion apply to the selected custom theme
  and use modal editor/import/delete dialogs, matching the original interaction
  structure.
- Inbox autopilot is implemented in Rust. It is off by default, runs only
  after classification for mail first seen after the initial import, handles
  only lowest-relevance automated mail in explicitly enabled non-Primary
  categories, protects pinned/important/security/ruled/correspondent mail,
  and changes only reversible local handled state.
- Sender logos are implemented in Rust. Avatars use cached company logos only
  outside privacy mode and fall back to deterministic initials. Lookup uses
  theSVG registry host/registrable-domain/name matching with a bounded local
  cache and a favicon fallback for display; Settings → Sender logos scans up
  to 300 cached sender domains with duplicate-scan protection.
- Notification preferences are implemented in Rust. In-app new-mail notices
  and action confirmations can be disabled independently; notice position and
  duration are configurable, errors remain until dismissed, zero-duration
  notices remain visible, and sender/subject/preview content is privacy-safe,
  sanitized and truncated. Desktop posting uses `rune-notify` for fresh unread
  non-archived mail after the first import, click-to-open selects locally
  cached mail when enabled, and newly missed held schedules emit one grouped
  content-free desktop notice per missed occurrence batch. In-app notices now
  use the original surface metrics, typed icon wells, title/detail structure,
  direction-aware entrance/exit motion, collapsed overflow behavior and
  hover/focus-paused dismissal timers; timer-expiry exits caused by background
  polling still lack the browser's guaranteed animated fold-out.
  Custom notification audio accepts WAV, MP3 or Ogg files up to 2 MiB,
  stores one private copy per profile, replaces the platform sound, plays once
  per arrival batch and stops after 30 seconds; removal and notification-reset
  restore the system sound only after confirmed removal.
  Favicons use bounded positive and negative memory, coalesced bounded
  network work, strict image types, private disk cache entries, canonical cached-byte validation and expired-disk
  fallback after refresh failure.
- Search is exact-first, supports phrases/fields/exclusions, folds Latin
  diacritics and uses the one-Damerau typo fallback only for eligible plain
  words after exact matching fails.
- Sender formatting is parsed into the allowlisted content model in
  `emc2-core/src/content.rs`; scripts, active elements, unsafe URLs and unsafe
  stylesheet constructs are not rendered.
- Privacy redaction covers names, addresses, postal lines and private image
  URLs. Remote-image fetching rejects private or non-HTTPS sources before
  network access and is bounded to 5 MiB.
- Done/archive semantics preserve local pin, snooze, handled and review state. Provider archive/restore no longer clears snooze; Move to Inbox, unsnooze and unhandle are independent actions, snooze requires actionable non-sent/non-archived mail plus a future time within one year, and sent mail exposes only pin/trash/compose-style actions like the Electron controls.
  Handled mail is local and reversible; it is not provider deletion.
- Draft and outbox operations use exact source revisions. Draft attachments
  use the Electron schema: safe filename/MIME metadata, canonical inline
  base64 up to 512 KiB per file and 1 MiB total, hyphenated UUID stored
  references, per-file 25 MiB stored size, at most 20 attachments and 25 MiB
  total bytes. Undo restores a
  draft only before provider submission. Unknown send outcomes require manual
  delivery review; a Sent-copy warning means delivery succeeded and is never a
  reason to retry. Archive publishes its provider-action success notice
  without a local Undo receipt. Pin/unpin, snooze/unsnooze and handle/unhandle
  publish the exact local-action success copy with Undo receipts that bind
  account identity and a post-action semantic mail fingerprint, remain blocked
  while the original mutation/sync/modal work is pending, stay available while
  busy and are consumed without reverting after an intervening write. Backend
  completion events now keep per-mail mutation busy state active until
  provider/local persistence finishes. Opening a message is not blocked by a
  pending mutation, but its read update and other archive/snooze/handled/pin/
  trash/inbox/read mutations wait for that mail action or active send enqueue;
  one busy row blocks the whole bulk action, and bulk selection resolves
  composite account/message keys exactly while refusing ambiguous bare ids. Mail-list
  bulk buttons, confirmations, row quick actions and row opening all route
  through that shared mutation pipeline rather than writing mail records
  directly. Bulk read/unread work groups by account and
  uses Gmail `batchModify` or eligible IMAP Inbox UID batching; provider-
  untouched rows fall back singly, while post-submission partial failures are
  treated as unknown and are not retried automatically. Structured bulk
  outcome review is implemented: submitted results are done, failed or
  unknown, whole-batch request failures are unknown for every submitted row,
  provider-attempted individual errors are unknown, pre-provider/local errors
  are failed, successful batches publish only the original success notice, and
  partial outcomes remain in nested Review action results / See failed and
  unknown messages disclosures until dismissed. Bulk controls expose the
  original read/unread/archive-or-Done/inbox/snooze/pin/unpin/trash action set
  without a bulk Handled action, separate Pin and Unpin actions for mixed
  selections, and sync/pending/busy blocking of the entire submission. The
  exact Electron random-ciphertext record-version plus HMAC receipt token
  representation is still approximated by in-memory semantic fingerprints.
  Selection submission preserves click insertion order. Bulk Snooze/Trash use
  the centered Electron dialog forms, and archive/inbox/snooze/pin/unpin/trash
  carry explicit action identity into backend execution: pin/unpin/snooze are
  local-only, repeated archive operations still reach the provider, Trash uses
  the provider trash operation and removes the cached row, and row Trash quick
  actions open the single-message confirmation dialog. Remaining bulk gaps are
  optimistic local mutation before canonical reload, no separate Rust
  refresh-failure outcome signal, and IMAP success confirmation limited by the
  protocol crate's command result surface.
- MCP is loopback-only on the original fixed `127.0.0.1:32145/mcp` endpoint
  and off by default. The legacy/master token has no account access. Agent
  grants enforce exact account/tool scope, proposal digests and current
  conversation evidence.
- `create_project` and `track_commitment` require explicit grants, same-account
  evidence and UUID request IDs. Exact replay is idempotent; changed input does
  not overwrite existing work.

## Current native-shell gaps

The Rust shell deliberately surfaces some incomplete integrations instead of
pretending parity:

- Sidebar provider marks, account rows and the account/sync/settings footer now
  mirror the Electron structure closely, including separate account-warning
  controls, account-settings focus targets, hover/focus-revealed fold
  chevrons, original group spacing, sticky opaque fold headings, asymmetric
  selection washes and accent-soft count pills; the exact sliding selection
  animation and sticky push-off timing are still not proven pixel- or
  timing-exact. Accounts settings now mirror the
  connected/connect group structure, privacy-safe account rows and inline
  provider choices and a blocking modal disconnect confirmation with the
  original warning copy, but platform-native browser confirm chrome and exact
  wrapping behavior are still not fully mirrored. Sorting details and Google
  setup/sorting keys and MCP connection controls now use native collapsible
  disclosures; their summary row chrome and expansion animation are close but
  not pixel/timing identical. About facts now use the original sync, closing,
  notification, archive, snooze, disconnect and credential-storage explanations.
- Calendar invitation display now includes local RSVP preparation and cancellation/reply application with strict fingerprint, identity, uniqueness and review checks. Inbound `text/calendar` invitations use the conservative single-event iCalendar parser, including modern time-zone resolution and explicit ambiguous/nonexistent-time rejection. Reviewed invitation drafts generate `invitation.ics` at send time only after validating the current draft, event revision, source fingerprint, recipients and account identity. Local organizer-side event invitation/cancellation preparation is implemented with strict revision, idempotency, sequence and send-time validation. Google Calendar OAuth access connection/reconsent is implemented with exact scope handling. Read synchronization is implemented for up to 20 selected calendars with bounded calendar/event pagination, six cached month windows, stale-error marking, generation invalidation and read-only cached events. Invitation-bound Google RSVP writes are implemented for a unique non-stale cached Google event, including request identity, source/account/generation validation, attendee identity checks, unknown-outcome persistence and read-only reconciliation. Google meeting creation is implemented for local events with deterministic operation identity, unknown-outcome reconciliation, Meet creation, attendee notification requests and encrypted cache updates. Google mail/calendar HTTP endpoints are injectable for loopback synthetic integration tests; token exchange/profile plus Gmail inbox and Calendar free/busy request paths are covered locally, while live Google behavior remains unverified. Stale cached events remain visible with the stale-cache warning like Electron.
- Mail list rows now use the final Electron typography and ordering more closely: 14 px sender/subject text in both densities, fixed full-width sender columns, metadata after the preview, outline-only relevance chips with the original 14-character word-cap labels, multi-account-only color dots, exact importance/pin glyph placement and colors, date width/color treatment, asymmetric avatar radii, privacy middle-dot initials, scaled unread dots and Gmail-style hover-action fades/button metrics. Checkbox overlay geometry, card line packing, exact truncation behavior and focus/hover animation timing are still not pixel-identical.
- Gmail custom labels now synchronize, render by account-specific label name and can be edited through the reader dialog with provider-confirmed writes. The mail-list Gmail-label filter is implemented account-scoped in the combined toolbar filter popover, which also includes read/relevance/sort controls, pinned shortcuts, reset, click-outside dismissal, original popover border/backdrop/shadow metrics and 180 ms entrance motion. Dropdown triggers use the browser 30 px surface treatment, popups align at the trigger left edge, and dropdown rows use the browser 36 px height/5 px radius plus selected-row active wash metrics; row padding/typography and precise layout metrics are still not pixel-identical.
- The app shell mail-list width now uses the original text-scaled 31vw clamp at runtime.
- Automatic storage maintenance is implemented like Electron's `StorageMaintenance`: a five-minute probe while the backend is idle (no queued commands, no in-flight attachment/expansion/search work, mail work completed at least a minute ago), orphan inventory cleanup due every 24 hours with clock-skew protection, VACUUM only when free pages exceed both 16 MiB and a 20% freelist share, a six-hour success cooldown and doubling failure backoff from 30 minutes (capped at the cooldown, at most four retries).

- A main-process timer syncs every account every five minutes independent of window visibility, exactly like the Electron desktop process; the event-driven watches are layered recovery/latency mechanisms on top of this periodic baseline, not replacements.

- Event-driven mailbox sync is implemented like Electron: IMAP accounts (every non-API-Gmail provider with IMAP host and password) hold one IDLE watch connection that only examines INBOX — fetching always runs through the ordinary sync path so flag reads cannot feed back. Wakeups debounce 100ms before triggering the account sync; broken watch connections retry with the 1s doubling backoff capped at 30s, give up after five retries and recover through reconcile on later account/sync events. Gmail API accounts poll the cheap `historyId` profile revision every 15s with doubling backoff capped at 5 minutes, only running a full sync when the revision changes; the marker never advances on a failed or partial sync (verified against observed sync pickup/settlement, not just enqueueing). The IMAP wire path is harness-verified end-to-end (EXAMINE, `+ idling`, untagged EXISTS wakeup, DONE termination). Live-server IDLE dialects and Gmail revision behavior remain unverified without real accounts.

- IMAP single and bulk read/unread mutations now use Electron's non-silent STORE command shape. Like imapflow, adding `\Seen` is preflighted against permanent flags/`\*` while removing it is always permitted, a tagged STORE success is accepted without inspecting optional FETCH responses, and any STORE command failure becomes the exact singular/plural “Could not mark … Sync and try again.” outcome; in bulk execution affected attempted rows remain unknown and are never retried automatically. UIDVALIDITY mismatches and ineligible rows remain untouched/fallback rather than unknown. Rust cannot distinguish a missing PERMANENTFLAGS list from an explicitly empty one with the current IMAP crate, so both are treated as unrestricted. A loopback IMAP protocol harness now verifies the exact wire shape end-to-end: non-silent STORE for single and batch read/unread, atomic MOVE archive rebinding through the capture-tee COPYUID recovery (the crate strips tagged completion lines, which hid COPYUID until the tee was added), and the UIDVALIDITY-mismatch no-mutation guarantee. Full sync/fetch behavior and real-server dialects remain unverified without live accounts.
- Read-on-open and manual Mark as read now use the Electron pending-read contract: no optimistic unread/UNREAD-label change, pending duplicate coalescing, only Sent/bulk/mutation guards at submission, provider-confirmed backend reads that reread the latest encrypted record before writing, exact post-completion id/account/remote identity checks, absent-label preservation, retry and post-success refresh notices, reader “Marking as read…”/“Read update pending.” state, and pending-read participation in row/account busy checks. Unread remains a separate ordinary mutation path as in Electron. The strictly sequential backend worker supersedes the Electron `runMailWork` ordering and snapshot revision guards: every command is fully awaited before the next starts and snapshots publish in completion order, so overlapping stale writes cannot occur. MCP agent mutations are proposal-based and do not bypass the store invariants.
- Individual archive, inbox restoration, manual mark-unread and Move to Trash are non-optimistic: the row is locked in `mail_mutations`, the explicit backend action runs against the canonical cached row, and local state changes only through the post-provider store write/snapshot. Success copy is published from the completion event rather than at submission. Trash failures append "Check your provider before trying again."; other mutation failures surface the server error text; bulk-row failures produce no raw error toast because the outcome review owns them. Backend mail-mutation commands no longer emit generic error notices — `MailSaveFinished` is the single error channel. Pin/unpin, snooze/unsnooze and handle/unhandle follow the same confirmed round trip through desired-state `SaveMail` submissions, and Undo receipts are built from the backend-issued post-write row fingerprint carried by `MailSaveFinished` (the semantic equivalent of the Electron HMAC receipt/version pair; restart invalidation and the exact HMAC token format are not reproduced). Undo validates the fingerprint against the current row, restores non-optimistically with "Local action undone." success copy, and surfaces the exact conflict copy.
- Bulk submissions are non-optimistic like Electron: rows are locked in the batch/mutation sets while cached state stays unchanged until per-row completion. Demo completion simulates the backend result for `SaveMailBulkAction`/`SaveMailReadBatch` commands. Sent rows in a bulk batch are immediate failed items without provider work.
- The Electron `backgroundActions` resource scopes are implemented as `ActionScope` (connect/accounts/account/settings section) with the exact conflict matrix: backup conflicts with every scope, accounts conflicts with each account scope, exclusive connection/backup scopes conflict with all provider work, and identical scopes conflict. Scoped commands are followed by a `FinishActionScope` marker that the sequential backend worker turns into `ScopedActionFinished`. `scope_busy` reproduces the Electron formula including exclusive-scope blocking during pending mail work/reads, and mail mutations are blocked by active exclusive/accounts/matching-account scopes. Remaining gaps: settings forms now disable scoped controls while their scope is busy; scoped operations publish their exact success copy after confirmed completion, and rename/autopilot saves are non-optimistic with the canonical snapshot carrying values back.


- Provider Sent evidence synchronization is implemented like Electron: Sent/All cached expose Fetch Sent with the original per-account title and exact success/partial-failure notices, Workbench actions/projects/calendar expose the coverage footer, exact explanatory disclosure, per-account coverage text and Fetch up to 50 Sent messages controls. Gmail imports strict bounded SENT listings and raw messages with duplicate/page-token/label identity checks. IMAP requires one selectable non-INBOX Sent folder using declared SPECIAL-USE or the upstream localized-name classifier, reads the newest bounded sequence under a read-only mailbox selection, validates UID validity/next/message counts before and after, and derives `sent:<base64url mailbox>:<uidValidity>:<uid>` identities. Backend import validates account id/provider/email/credential identity before and after provider work, applies the exact merge field contract, persists encrypted messages and success/failure coverage, and conversation/work surfaces consume those coverage records. Live provider behavior remains unverified. The synchronous IMAP implementation does not reproduce imapflow XLIST selection or streaming backpressure exactly, Workbench placement/control chrome is approximate, and coverage timestamps use an en-US-like local format rather than the browser locale exact string.
- Gmail full-conversation expansion is implemented from the reader: one explicit Load full conversation control per opened Gmail thread, serialized provider access, exact thread-id shape and 100-message bounds, per-message raw identity validation, account id/provider/email/credential identity checks before and after provider reads, encrypted upserts preserving local sort/placement/snooze/pin/handled state, and the original inline cached-mail failure notice. IMAP remains cached-reference-only as in Electron. Conversation interaction now matches the original default expansion model (only the selected message), non-selected Select for actions controls, per-message scoped context menus, Enter/arrow/Home/End row behavior, and the exact missing-message coverage disclosure backed by synchronized sent-coverage records. Reader chrome now follows the final Electron structure and metrics more closely: scaled subject/sender/recipient/date type, separate To/Cc lines, asymmetric privacy-safe avatars, active star pinning in 30 px message-header actions, the 48 px wide-layout body indent and exact outlined reply-pill dimensions. Reader toolbars use Back, grouped triage controls, Reply, compact secondary overflow containing only Read/Unread/Pin/Track/Meeting, labelled inline secondary controls, 32 px tools, group separators and the dark-scheme ephemeral per-message Light background paper surface. Conversation article packing, collapsed-row overlay geometry, sender-formatted line metrics, exact overflow group spacing/frame padding and every hover/focus color transition are still not pixel-identical.
- The Teach dialog now uses the Electron title/copy/select order, conditional literal input, reason field, apply-existing choice and reviewed-preview/apply flow. Rules are always account-scoped, do not receive an automatic tab override, use the original default reason, replace an existing rule for the same account/sender/condition, exclude all currently cached account mail when future-only is selected and update existing matches only when requested. Compiled previews use the same competing-rule priority, newest-candidate ordering, 10 examples, deterministic direct-question wording and privacy-safe `Example N` subjects. Teach can open while the source message already has a mutation pending; that busy state disables preview/apply inside the dialog instead. Native select chrome/popup metrics and pending/spinner states remain imperfect; literal/reason input limits and the small check icon in Apply are implemented.
- Forward preparation is backend-mediated and mutation-tracked like Electron. The backend creates an encrypted draft from cached plain text only, never sender HTML/threading metadata, and includes validated cached inline or completed stored attachments in order within the original count/byte limits while naming omitted files. The renderer admits one request, blocks it while that mail or compose/send work is busy, and validates generation, navigation context, account existence and source account/remote identity before opening the delayed composer. Invalid completion keeps the draft recoverable with the exact background no-send notice; preparation failure uses the exact no-send failure notice. Rust upload references are accepted only when the encrypted upload metadata and size still match the source attachment, which is stricter than Electron's reference-shape check but required by the store's attachment identity validation.
- Dialog panels now use measured content heights to become bounded vertical scroll viewports at the original 90dvh maximum instead of permanently clipping overflow. The measurement feedback is a native approximation of CSS automatic height plus `overflow: auto`; exact bottom-padding semantics, first-frame height and browser scrollbar presentation are still not pixel-identical.
- Mail context menus now open at pointer coordinates or the focused row's bottom-left, anchor to quick/reader triggers, expose the canonical independent read/unread and conditional snooze-return entries, cycle enabled items by keyboard and return focus on dismissal. Snooze uses the same menu surface with presets, exact custom-form structure and future-time validation. The selected-row hover wash, exact 36 px item metrics, window resize/blur dismissal, the 180 ms opacity/vertical entrance animation, 12 px backdrop blur, and the 12 px/32 px browser shadow metrics are implemented. Pointer- and trigger-opened menus now measure their opening position/panel and slide inside the viewport like the browser clamp instead of flipping. The first frame of a trigger-opened menu can still use Rune anchored placement before that measurement is available.
- Saved-view open/create/rename/delete commands are implemented with exact Electron wildcard semantics, validation, revision-checked encrypted persistence and privacy-masked command labels. The toolbar Save button and command palette are wired; native dialog panels now use the original translucent surface, radius, border, backdrop blur, shadow metrics, viewport padding, viewport width/90dvh clamping, scrim fade, exact 420 ms multi-stop spring entrance, 24 px padding, borderless 17 px title treatment, form-action separation/button metrics and settings-form gaps/copy typography, while dialog-specific control chrome and remaining content structure are still not pixel-identical, and there is no installed-profile proof for legacy malformed saved-view data beyond compatibility normalization.
- Oversized Gmail sync recovery is implemented through bounded `format=full` metadata reads: unavailable bodies are marked explicitly and Google attachment locators retain exact size/identity for later retrieval. IMAP oversized-message envelope/bodystructure recovery is implemented, including estimated attachment identities. Gmail provider attachment download/rebinding is implemented with exact metadata identity validation, streaming incremental base64/JSON decoding, active-I/O cancellation, streamed encrypted upload writes, and size/source-hash validation. IMAP retrieval is implemented with exact metadata/part validation, bounded literal reads, incremental base64/quoted-printable transfer decoding, socket-shutdown cancellation and streamed encrypted writes. Image attachment previewing is implemented with the original type/size limits and privacy clearing. Reader downloads expose loading state and cancellation that prevents caching/rebinding; cancellation aborts active provider streaming and erases partial encrypted uploads. Provider-held files use one click followed by retrieval, encrypted rebinding and writing; all downloads use browser-style automatic system-download-directory targets with sanitized non-overwriting collision names rather than a save dialog.
- Provider-backed inbox restoration is implemented for Gmail and IMAP. The IMAP path validates archived mailbox bindings and envelope Message-ID identity, uses COPY for Gmail IMAP and atomic MOVE/IMAP4rev2 otherwise, requires UIDPLUS for restoration and consumes native COPYUID destination identity. Live server behavior remains unverified, and the lowest-level cleanup/cancellation socket behavior is still not exact.
- Pop-out composer modal behavior now traps focus and saves/closes on Escape like Electron, with composer-owned popups inside the modal scope; its keyboard scope now blocks mail mutations while preserving the original search, privacy, settings, sidebar, compose, help and history actions.
- Pop-out composer presentation now follows the current Electron floating-window bounds, insets, radius tiers, opaque surface and small-window full-screen behavior; the minimized title bar uses the original compact icon controls and the footer uses the original spacing/Send height, while edge/corner resizing now uses the original directional math, viewport-clamped drag state and immediate hit targets, and the footer now uses original Keep draft semantics with the desktop control hidden, while the finest control internals remain imperfect.
- Rich compose formatting is implemented through the native rich text editor.
  Inline link controls now use the original ordering, labels, validation copy,
  Enter submission and Escape/cancel semantics. Non-empty compose bodies veil
  and reveal through the native focus scope, empty focused editors remain
  editable while typing, entered link addresses are masked/restored without
  being discarded, rich-body paste inserts plain clipboard text, and revealing
  preserves caret/selection. The finest privacy-focus timing is still not
  pixel-exact with Electron.
- BIMI DNS logo lookup, registry+BIMI unknown-domain negative caching and the
  Electron favicon memory/coalescing/concurrency contracts and bounded
  per-domain registry/BIMI resolution are implemented, including shared in-flight registry downloads, stored-fetch-time freshness and stale offline fallback.
  Exact renderer cache timing and any remaining multi-request scheduling
  interactions are still not proven pixel- or timing-exact.
- Custom notification audio import, private storage, playback and reset are
  implemented. Desktop notification clicks show/focus the native window through
  activation tokens or notification links and can open locally cached mail.
  In-app-only system sound uses a synthesized fallback tone when desktop
  notifications are disabled; the operating-system bell timbre and visual
  presentation are still not proven pixel- or sound-exact.
- Contact CSV/vCard import is implemented with the original provider guidance, strict 512 KiB/5000-entry parser limits, privacy-safe destination selection, preview revisions, changed-name opt-in, transactional encrypted application and conflict repreview. The flow is covered by synthetic UI/store tests, not installed-application proof.
- Saved-contact add/edit/delete and recent-recipient removal are wired through the native workspace and encrypted store. The delete confirmation uses native dialog chrome rather than browser confirm chrome, and contact section navigation/editing placement is still not pixel-identical to Electron.
- Workspace backup export and import are manual in the original app too, and
  backup contents now sit behind the original disclosure; the wired UI flow is
  covered by synthetic tests rather than an installed or real-account verification.
- Manual and guarded one-click scoped OpenCode client configuration are
  implemented. The one-click flow has synthetic filesystem coverage, but not an
  installed-application proof on every desktop platform. Google
  OAuth credentials and decision-model provider keys share the Settings →
  Google and connections form like the Electron client. The native OAuth
  loopback setup text and exact icon/spacing details still differ from the
  Electron hosted-callback instructions.
- Settings → About can check GitHub releases manually and verifies
  `SHA256SUMS.txt`, but there is no background auto-installer or
  self-updating binary replacement; downloading and installing an archive
  stays manual.
- There is no signed or notarized
  installer, no automatic release publication, and no browser target, phone
  pairing target or Node CLI for the Rust client. Closing the window keeps the
  app running in the background like the Electron shell; the Windows/Linux tray
  reopens it or quits explicitly, while macOS has no status-bar tray. The shell
  implements the 52-point draggable titlebar and window-control style/side
  choices, though Linux compositors that insist on server-side frames cannot
  make their native frame disappear and therefore cannot fully match the
  frameless Electron presentation there.
- Startup migrates the legacy “Aggregate Mail” profile once before opening the
  default encrypted profile, using the same no-overwrite carried-entry contract;
  explicit profiles are not migrated. Nested Electron `mail/` layout contents are
  still inspected read-only rather than transformed.

- Offer times are implemented for explicit local-only checks: encrypted availability settings, deterministic fingerprinted check identity/replay, at most 31 dates and 200 slots, local busy exclusion, reviewed reply-draft preparation and explicit local booking are all transactional. Google free/busy calendar selection is implemented through explicit per-calendar consent-checked reads with account/generation validation; live Google behavior remains unverified, and slots are day-grouped, selected-calendar coverage and checked-snapshot metadata are shown, pending operations lock the controls, invalid or incomplete input disables checking, and Escape returns focus to the trigger, while exact layout metrics and animation remain close but not pixel-identical to the Electron popover.
- Ordinary local event creation, editing and deletion are now connected, including Schedule meeting from mail, stable creation ids, linked-source/account checks, invited-event account protection, privacy-safe account dropdown choices, disconnected-account normalization and confirmed deletion. Date/time controls now expose application-drawn browser-style calendar and clock accessories: date fields open an anchored month grid with adjacent-month days, today/selected state and range enforcement, while time and combined datetime fields expose hour/minute picker columns. Event, snooze, offer and scheduled-send controls implement the original bounds and browser-style segment keyboard navigation/stepping, and working-time edits do not invalidate checked slots until availability is explicitly saved. This is still not the browser/platform date-time control: the picker hour column now follows the POSIX-locale 12/24-hour choice, while native animation/chrome metrics, full assistive-technology behavior, typed-segment display formatting and every focus interaction remain gaps. Calendar grids support arrow-day/week movement, Home/End week edges, PageUp/PageDown month movement and Enter/Space selection.

Treat these as gaps. Do not remove the warnings or cite removed Electron
controls as proof.

## Standalone Android client

`android/` remains an independent Java/Android IMAP and SMTP client. It keeps
its own bounded offline state and neither runs nor migrates desktop data. Its
commands, limits and proof boundaries remain in [Android](android.md) and
[ADR 0079](adr/0079-standalone-android-client.md).

## Historical Electron-era notes

Accepted ADRs, `docs/changelog-legacy.md`, historical `*-plan.md` files and old
release records remain useful history but are not active implementation facts.
In particular, references to `desktop/`, `src/`, `server/`, `shared/`,
`package.json`, Node 24, Electron safeStorage as the live implementation,
React components, Vite development servers, browser/phone access, AppImages,
DMGs, Windows installers, updater manifests and Node CLI commands describe the
removed implementation unless a current Rust document explicitly says otherwise.

Some product semantics originated in those records and remain valid only where
ported into `crates/` and covered by current Rust tests. When behavior is not
ported, document the gap rather than treating the historical receipt as current
proof. Never rewrite accepted ADRs; new corrections or replacements belong in a
new numbered ADR.
