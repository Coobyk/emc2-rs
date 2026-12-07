# Changelog

Entries describe user-visible changes. Published versions are newest first.
[Legacy development notes](docs/changelog-legacy.md) preserve the earlier
unversioned history without treating it as a release record.

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:10a62c2f2d2afe77c5bf0f5fc94b37678824483358a7fec6cf871a95dbeb33d9 -->

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:2548ff6ff60a7e641b103dd2390c90fd86774099f2aaf599ea0ea6de8b42b846 -->

## Unreleased

- Mail now stays current through the desktop original's five-minute periodic full sync, independent of window visibility; the event-driven IMAP IDLE and Gmail revision watches layer on top rather than replace it.

- Backup exports now write atomically: a unique sibling temporary file is fsynced and renamed over the target, so interrupted exports never leave a partial backup and exporting over an existing backup succeeds like the desktop original.

- Automatic storage maintenance now runs like Electron: a five-minute probe while the backend is idle, orphan attachment/upload inventory cleanup every 24 hours, VACUUM only when the freelist exceeds both 16 MiB and a 20% share, a six-hour success cooldown and doubling failure backoff from thirty minutes.

- IMAP inboxes now sync event-driven: each eligible account holds an IDLE watch connection that only examines INBOX, debounces change wakeups for 100ms and retries broken connections with the Electron backoff schedule (1s doubling, capped at 30s, five retries with bounded recovery through reconcile).
- Gmail mailboxes now poll the cheap `historyId` profile revision every 15s (doubling backoff capped at 5 minutes) and only run a full sync when the revision changes; the marker never advances on a failed or partial sync, so no change can be silently missed.
- IMAP IDLE watch is harness-verified end to end over the wire protocol: EXAMINE INBOX, `+ idling`, untagged EXISTS wakeup, DONE termination.

- Provider-backed older-mail search is harness-verified over the wire: exact UID SEARCH query shapes reach every declared archive/Sent role and envelope identity reads deduplicate hits.

- Mail-row quick-action labels now match the original exactly: "Mark as read"/"Mark as unread", "Move to Trash", "Pin email"/"Unpin email" and the lowercase "Return to inbox".

- The loopback IMAP harness now covers the core inbox sync path end-to-end: SELECT, metadata scan, BODY.PEEK literal transfer, raw-message parsing, flag mapping and mailbox binding.

- Gmail-over-IMAP archive is harness-verified in both directions: atomic MOVE into a declared All Mail mailbox, and fail-closed behavior without one.

- The loopback IMAP harness now answers `(UID ENVELOPE)` fetches, so inbox restoration is verified end-to-end: envelope Message-ID validation before mutation, atomic MOVE back to INBOX, and COPYUID identity rebinding.

- The loopback IMAP harness now also covers atomic MOVE trash targeting and fail-closed mutation behavior when the server rejects a STORE command.

- Fixed a live IMAP mutation bug: copy/move mailbox rebinding never took effect because the protocol crate strips tagged completion lines, making the COPYUID response code invisible to the identity parser. Copy/move identity is now recovered from a capture tee on the transport stream, so archive, trash and inbox-restore correctly rebind rows to their new UIDs.
- Added a loopback IMAP protocol harness: a scripted in-process server verifies the exact wire shape of read/unread STORE commands (non-silent, batch-joined), atomic MOVE archive rebinding with COPYUID identity, and the UIDVALIDITY-mismatch guarantee that stale rows never reach the server. Plaintext loopback is gated behind an explicit opt-in and never applies to remote hosts.

- Reader back control now carries the original "Back to mail list" accessible label while keeping the short visible text.

- Time-picker hour columns now use 12-hour AM/PM labels in locales whose browsers show a 12-hour clock (en-US and kin), detected from POSIX locale variables; 24-hour locales keep the zero-padded column.

- Collapsed conversation rows reserve the Electron "Select for actions" footprint (20px/6px asymmetric padding), so the message time no longer collides with the action link.

- Search placeholder copy matches the original exactly ("Search all mail"). Backend-interlock documentation now records that the strictly sequential worker supersedes the Electron `runMailWork` ordering and snapshot-revision guards architecturally.

- Mail-list empty states now use the exact original copy and structure: per-view titles ("No cached Sent mail", "No snoozed mail", "No emails handled yet", "No archived mail", "Nothing in {tab}"), the designed "{tab} is clear" inbox moment, the exact handled explanation, "No accounts connected", "No matching mail" with "Reset filters and sort", and a "Syncing" disabled state on the sync action.

- Comfortable-density card rows in the split mail list now match the original 100px three-line structure with separate subject and preview lines instead of a compressed combined row; compact density keeps the single-line 48px form.

- Mail actions are no longer blocked while a send is in flight, matching the Electron `mailBusy` contract exactly: busy covers scopes, bulk batches, mutations, pending reads and draft admission, but never sending itself. Undo guards drop the same incorrect send coupling.

- Undo is globally single-flight like the Electron undo lock: while an inverse restoration is being confirmed, other undo receipts stay available instead of submitting concurrently, and the lock releases only when that inverse completes.

- Account rename and inbox-autopilot saves are no longer optimistic: the canonical snapshot carries the confirmed value back, the rename form stays open until the scoped outcome arrives, closes only on success, and shows the exact inline error "Could not rename account. Try again." on failure, matching the Electron AccountNameForm behavior.

- Scoped settings and account operations now publish their exact Electron success copy only after the backend confirms the scoped command succeeded: "Account disconnected.", "Account name saved.", "Inbox autopilot saved.", "Rule removed. Local sorting reapplied." and "Connection settings saved." The scope-finished marker carries the outcome of the immediately preceding command through the sequential worker, so failures surface only the error notice. Move to Trash now refuses while syncing and for archived non-Gmail mail without a Message-ID inside the action itself, matching the Electron `moveToTrash` guard.

- Settings forms now disable their scoped controls while their background action scope is busy, matching the Electron `pending(section) = busy || scopeBusy(...)` wiring: connection inputs and save, backup export/preview/import, inbox-autopilot category switches and rule removal, privacy word editing, MCP enable/sending/token controls, compose signature/template actions, and the branding logo scan all inert during conflicting scoped work.

- Local pin, unpin, snooze, unsnooze, handle and unhandle actions are no longer optimistic: they submit the desired row state, apply it only after the store write completes, and build their Undo receipt from the backend-issued post-write row fingerprint, matching the Electron server receipt semantics. Undo itself is validated against the current row fingerprint, restores through the same confirmed round trip, consumes its receipt one-shot, stays available while conflicting work is pending, and uses the exact conflict copy "Undo unavailable: the email changed or this action is no longer current." wrapped in "Undo was not confirmed and was not retried. Refresh mail before acting again."; confirmed undos toast "Local action undone." Success toasts are suppressed when notification confirmations are disabled, matching the Electron toast gate.

- Bulk mail actions no longer mutate rows optimistically: archive, inbox, trash, pin, snooze and read/unread batches keep the cached rows unchanged until backend completion, matching the Electron lock-then-confirm flow, with demo completion applying the same post-confirmation results.
- Background operations now use the Electron resource-scope interlocks: connecting accounts, disconnecting, renaming, retrying, Sent evidence sync, backup export/preview/import, connection settings, sorting rules and autopilot, privacy words, MCP settings and compose preferences each activate their exact account/accounts/connect/settings scope; conflicting scopes are refused, exclusive connection/backup work is blocked while mail mutations or pending reads are active, and active scopes block mail mutations for the affected accounts.
- Individual archive, inbox-restore, mark-unread and Move to Trash now wait for provider confirmation instead of mutating local state optimistically; success copy ("Email archived.", "Email moved to Trash.") is published only after the backend confirms, failures surface the exact Electron error copy including the Trash provider-check suffix, bulk rows stay silent inside the outcome review, and a confirmed Trash closes the reader.
- IMAP read/unread writes now use the original non-silent STORE commands and permanent-flag preflight, and collapse command failure into the original singular/plural “Could not mark … Sync and try again.” outcome rather than exposing transport-specific failure text.

- Read-on-open and manual Mark as read now use the Electron pending-read contract: the cached unread state is not changed optimistically, duplicate submissions are coalesced, Sent/bulk/mutation conflicts are enforced before submission, other mutations and selection controls stay locked while the provider write is pending, confirmation updates only the same account/message/remote identity and removes UNREAD without inventing labels, and failures or post-success refresh failures use the original retry/refresh notices. Reader controls expose “Marking as read…” and “Read update pending.” while the write is active.

- Sent evidence synchronization is now implemented: Sent and All cached expose the original Fetch Sent control, Workbench coverage exposes the exact evidence disclosure and per-account fetch controls, Gmail imports bounded raw Sent pages, IMAP imports through a strictly unique selectable localized Sent folder with read-only mailbox identity/stability validation, imported evidence is encrypted with the Electron merge contract, success/failure coverage is persisted for conversation completeness notes, and the original success/partial-failure notices are used.

- Conversation interaction now matches the Electron reader more closely: opening a conversation expands only the selected message by default, every other message exposes Select for actions and a message-scoped context menu, conversation rows support Enter/Left/Right/Up/Down/Home/End expand/collapse/focus behavior, and missing-message coverage is hidden behind the original disclosure with exact older/Sent, IMAP-reference and sent-import limitation notes.

- Gmail conversations can now load their full provider thread from the reader. Expansion uses the bounded Gmail thread/message identity checks, preserves local category/relevance/reason/archive/snooze/pin/handled state, stores returned messages and cached attachments encrypted, and keeps cached mail available with the original inline failure notice when provider expansion cannot complete.

- Draft attachment validation now matches the Electron schema: safe filename/MIME metadata, canonical inline base64 up to 512 KiB per file and 1 MiB total, hyphenated UUID stored references, per-file 25 MiB stored size, 20 attachments and 25 MiB total. Forward preparation covers both encrypted cached inline bytes and completed stored upload references.

- Forward now uses backend preparation like Electron: one mutation-tracked request per source message, no duplicate or composer replacement while busy, persisted encrypted drafts built from cached plain text with validated cached/stored attachments and explicit omission names, exact no-send failure/background notices, and generation/navigation/source/account invalidation before the delayed composer opens. The composer title follows the draft contract rather than a separate Forward mode.

- Single-message local action receipts now match Electron semantics and copy: archive publishes “Email archived.” without a local Undo receipt, pin/unpin, snooze/unsnooze and handle/unhandle publish their exact success copy with Undo, manual Handled records do not invent a reason, stale Undo remains conflict-protected, and Gmail-label saving marks the message mutation-busy while the provider write is pending.

- Teach dialogs now enforce the original 300-character literal-condition and 500-character reason limits, allow Teach to open while that message has a mutation pending while disabling preview/apply inside the dialog, and show the original small confirmation icon in the reviewed-rule apply action.

- Bulk Snooze and Trash now use the original centered dialogs: Snooze selected messages has one browser-style datetime input with future/one-year validation and a count-specific submit button, Trash asks the exact recovery warning before submission, row Trash quick actions open the single-message confirmation dialog, selection submission preserves click insertion order, and archive/inbox/snooze/pin/unpin/trash execution carries the explicit action through the backend instead of inferring it from optimistic field diffs. Trash now uses the provider trash operation and removes the cached row; repeated archive operations still reach the provider, while pin/unpin/snooze remain local-only.

- Bulk mail actions now expose the original action set and outcome review contract: separate Pin/Unpin controls, no bulk Handled action, mixed selections keep non-Sent actions visible, one busy row or an active sync blocks the whole submission, read/unread batch failures keep every affected row reviewable as unknown, provider-attempted individual failures are unknown while pre-provider/local failures are failed, partial outcomes can be expanded to failed/unknown message rows and dismissed, and successful batches publish the original “N messages updated.” notice without retaining review chrome.

- Mail-list bulk buttons, confirmations, row quick actions and opening rows now use the shared mutation pipeline instead of local direct writes: read/unread uses provider batching, archive/snooze/pin/trash/inbox operations track per-mail busy state, one busy row blocks the whole action, independent snooze/handled state is preserved, and composite row keys resolve exact account/message pairs without acting on ambiguous bare ids.

- Bulk read/unread actions now use the Electron provider batching contract: messages are grouped by account, Gmail uses one `batchModify` request, IMAP batches only plain nonzero Inbox UIDs without archive/mailbox bindings, untouched messages fall back to the single-message path, and post-submission partial failures mark rows unknown without guessing or retrying them. Composite bulk-selection keys now resolve to the exact account/message identity for every bulk action.

- Mail actions now follow the Electron pending-mutation interlock more closely: opening mail can still happen while a read update is pending, but archive/snooze/handled/pin/trash/inbox/read mutations wait for that mail action or active send enqueue to finish, one busy row blocks the whole bulk operation, and demo/headless scenes complete synthetic mutations through the same state path.

- Local archive/handled/snooze Undo receipts now bind account identity and the post-action mail fingerprint, stay disabled or blocked while the original mutation/sync/modal work is pending, preserve the receipt while busy and consume it without reverting after an intervening write, while backend completion events keep reader action busy state active until provider/local persistence finishes.

- Reader toolbars now follow the Electron triage/Reply/secondary-action structure: Back, grouped Archive/Handled/Trash/Snooze controls, icon-only compact overflow with only Read/Unread/Pin/Track/Meeting, inline secondary controls in labelled layouts, sent/pending disabled states, exact Pin/Back/Track/Sun glyphs, 32 px tools, group separators and the dark-scheme per-message Light background paper surface that resets when another message opens.

- Mail actions now preserve snooze as an independent local flag through provider archive/restore operations, split Move to Inbox from Return to inbox/unsnooze, enforce the original one-year future snooze bound in the shared service and block read/archive/snooze/handled/inbox mutations for sent mail like the Electron controls.

- The Teach dialog now follows the Electron structure and rule contract: exact title/copy/select order, conditional literal input, reviewed compiled-rule preview, privacy-safe examples, account-scoped rules without an automatic tab override, the original default reason, same-rule replacement, future-only cached-message exclusions by default and optional reclassification of existing matches.

- Dialog panels now measure their content and become bounded vertical scroll viewports at the original 90dvh maximum instead of clipping overflowing content.

- Reader chrome now uses the original scaled subject/sender/recipient/date typography, asymmetric privacy-safe avatars, 30 px header actions with active star pinning, separate To/Cc lines, the 48 px wide-body indent, compact toolbar glyph/label metrics and exact outlined Reply/Reply all/Forward pill sizing.

- Mail list rows now use the final Electron row grammar more closely: 14 px sender/subject type in both densities, fixed sender columns, trailing account/status metadata, importance/pin glyphs, browser short status labels, exact preview/date color and weight treatment, asymmetric avatar radii, privacy-safe avatar initials, scaled unread dots and Gmail-style hover-action fade/button metrics.

- In-app toast notifications now use the original width/padding/radius/shadow, typed icon wells, title/detail typography, direction-aware entrance and exit motion, exact link/dismiss controls, collapsed overflow with Expand/Dismiss all behavior, newest-edge stacking and hover/focus-paused dismissal timers.

- Dialog form actions now use the original separated button layout, top border/spacing, 38 px neutral browser-button metrics, standard 540 px dialog width, 40 px form inputs and dialog form gaps/copy typography.

- Generic native dialogs now use the original 24 px padding, borderless 17 px title row and close-button metrics; the command palette uses the original 540 px width, instant opening, viewport-bounded results, grouped row ordering/metrics, hover selection, shortcuts and listbox semantics. Dialog panels also clamp to the original viewport width and 90dvh maximum height.

- Native dialog entrances now reproduce the Electron 420 ms multi-stop spring keyframes, and the composer uses the exact layered desktop shadow plus asymmetric Send corner radii.

- Composer keyboard shortcuts now follow Electron scoping: mail mutations stay blocked while composing, search/privacy/settings/sidebar remain available, and compose/help/history shortcuts save and close before continuing.

- Composer footers now use the original Keep draft semantics, hide that control in the desktop floating window, and preserve viewport-clamped resize state across further drags.

- The pop-out composer now has Electron-style edge and corner resizing with directional bounds, viewport clamping and immediate drag response.

- Google mail and Calendar HTTP endpoints are now isolated behind injectable endpoint configuration, with loopback synthetic integration coverage for token exchange, Gmail inbox retrieval, account identity and Calendar free/busy request behavior; production endpoints are unchanged.
- Attachment downloads now follow the browser object-url outcome instead of opening a save dialog: clicks write directly to the system download directory with sanitized filenames and non-overwriting `name (n).ext` collision handling, while provider-held files still retrieve/rebind encrypted bytes before the write.
- Gmail and IMAP attachment retrieval now use the Electron streaming contract more closely: metadata/part identity is validated first, provider bytes are parsed incrementally without materializing the encoded and decoded copies together, strict byte caps are enforced, cancellation aborts active provider I/O and socket reads, decoded chunks are appended incrementally to encrypted upload storage, partial uploads are erased on failure or cancellation, exact size/source-hash validation runs before rebinding, and upload completion no longer materializes every stored chunk at once. IMAP uses bounded literal reads with incremental base64/quoted-printable transfer decoding and validated mailbox/part identity.
- Date and time fields now use browser-style picker chrome in the native shell: calendar/clock accessories, anchored month grids with adjacent-month days, today/selected highlighting, hour/minute picker columns, keyboard grid movement/selection, outside/Escape dismissal with focus return, and range enforcement for event end dates, offer dates, snooze times and scheduled sends. Offer and scheduled-send fields also support segment keyboard navigation/stepping. The picker is an application-drawn approximation rather than the browser/platform control, so locale-specific 12-hour display, native animation and exact accessibility behavior remain incomplete.
- Mail context menus now follow the Electron anchored menu contract more closely: rows open them at the pointer or focused row bottom-left, quick/reader controls anchor to the trigger, the canonical action list includes independent read/unread entries plus conditional snooze return, enabled items cycle with Arrow/Home/End keys, Escape/Tab and outside dismissal return focus, menu actions preserve replacement dialogs, hover underlines the enabled item under the pointer, window blur/resize dismisses the menu, entrance motion matches the 180 ms browser cubic-bezier fade/vertical shift, item spacing/height and hover styling match the browser metrics, the panel uses backdrop blur and the browser shadow metrics, and snooze uses the same menu surface with preset hints, return action and custom datetime form. Pointer- and trigger-opened menus use browser-style measured slide clamping; trigger-opened placement can differ for the first frame before measurement.
- Offer times now support the Electron reviewed local-only workflow in the mail reader: encrypted availability preferences, deterministic free-time checks with source fingerprints, selectable slots, idempotent reply-draft preparation, explicit agreement-only booking into Calendar, replay/conflict protection and recipient time-zone validation/display, day-grouped slots, explicit Google calendar choices with coverage detail, exact checked-snapshot metadata, pending-operation input locking, validated check-button enablement and Escape/focus recovery. Google free/busy selection is explicit and consent-checked, while local-only mode remains available.
- Custom IMAP SMTP security now uses the Electron fixed 465/TLS or 587/STARTTLS selector instead of a free-form port field.
- Account connection detail dialogs now use fixed provider-specific titles/forms like Electron instead of switching provider pills mid-entry.
- Account connection forms now use the Electron provider guidance copy, expose official app-password help as an external link, and show the credential-storage footer in the dialog actions.
- Custom IMAP connection now carries the optional “IMAP username (if different)” through encrypted account credentials, uses password labeling like Electron, and disables duplicate/back navigation while the connection check is pending.
- IMAP archive, trash, read-state and inbox restoration now follow the Electron identity contract more closely: declared unique special-use folders, safe Archive creation, atomic MOVE/IMAP4rev2 checks, archived-message mailbox bindings, Message-ID validation, UIDPLUS requirements and native COPYUID destination identity instead of post-move Message-ID searches.
- Availability offers now resolve arbitrary IANA time zones in the core implementation, including exact wall-time slot grids, elapsed-duration checks across daylight-saving transitions, ambiguous/nonexistent local-time exclusion, UTC instant output and the original 31-local-date/200-slot bounds.
- Mail search now supports the Electron provider-history action inside the filter popover when exactly one account is selected: explicit Gmail/IMAP older-mail search, up to 100 matches, encrypted import of uncached results, exact coverage/operator-narrowing copy, cancellation and query/account-change invalidation. Cancellation/restart completions are generation-scoped so a discarded older worker cannot overwrite the newer search state.
- Contacts now support adding, editing, confirmed deletion and recent-recipient removal in the native workspace, using encrypted account-scoped contact writes and the original single-line/name/address validation.
- Contacts now support the Electron CSV/vCard import flow: provider export guidance, privacy-safe destination selection, strict UTF-8 file preview, changed-name review/update choice, revision-checked encrypted application, conflict repreview and exact completion counts.
- Saved views now support the full Electron command flow: save the current search/filter/sort state from the toolbar or Commands, open, rename and delete saved views with exact name/definition validation, revision-checked encrypted persistence, privacy-masked command names and unavailable account/label handling.
- Saved views now restore Gmail label and relevance filters as well as sort, and unavailable saved account/label references fail without changing the current location.
- The live mail list now uses the original text-scaled 31vw list-width clamp in the app shell, matching the already tested theme contract instead of the stale unscaled duplicate.
- The pop-out composer now participates in Rune modal focus management like the Electron dialog: Escape saves/closes it when not frozen, composer-owned popups remain inside its modal scope, and unrelated mail-pane controls are inert while composing.
- Composer controls now follow the Electron layout more closely: the title bar uses the 40 px compact spacing, Send later precedes the flexible save status, and Delete draft is a circular footer control rather than a title-bar action.
- The composer footer now follows the Electron floating-composer spacing more closely: no top hairline, 8/16/12 px padding rhythm, and a 34 px Send control.
- The minimized composer now uses the Electron 320×40 px title-bar presentation with compact icon-only restore, expand, and close controls.
- The pop-out composer now uses the current Electron floating-window metrics: 720/700 px desktop docked bounds with 20 px viewport insets, centered 1000 px expanded bounds, exact radius tiers, opaque surface, line-2 border, closer multi-shadow weighting, and full-screen small-window presentation.
- Filter dropdown controls now use the Electron surface fill at rest, left-aligned popups, and open dropdown rows use the selected-row wash for keyboard/pointer-active items.
- Corrected mail context-menu hover behavior to the current Electron cascade: enabled items use the selected-row wash on hover rather than underline-only feedback.
- Native dropdown rows now use the browser menu's 36 px height and 5 px row radius metrics.
- Native modal dialog panels now use the Electron translucent surface, 14 px radius, line color, 16 px backdrop blur, 24 px/64 px dialog shadow metrics, 24 px viewport padding, 200 ms scrim fade, and 420 ms spring-style panel entrance.
- Match the Electron mail filter popover more closely with dropdown controls for read status, relevance and sort, exact option labels/order, and popovers that stay open after a choice.
- Add guarded one-click OpenCode setup that edits only the user-level `mcp.emc2` entry, preserves JSONC comments/settings, asks before replacement and keeps a private backup.
- Guard the native window close path when an event form has unapplied edits or a compose draft/send is unresolved, and offer an explicit close-anyway confirmation.
- Agent grants now expose Advanced manual OpenCode setup with the original scoped `mcp.emc2` config shape; the backend copies the credential-bearing config through the secure clipboard path without rendering the secret.
- Local MCP now uses the original fixed loopback endpoint port and keeps `/mcp` in the reported endpoint consistently across server restarts, so client configuration remains stable.
- Mail read/sort/Gmail-label controls are now consolidated in the toolbar filter popover like Electron, including the account-scoped privacy-safe label dropdown, instead of being duplicated in the mail rails.
- The mail filter popover now includes the original pinned-mail shortcuts, conditional reset action, exact section labels, current-view preservation for pinned search, click-outside dismissal, original border/backdrop/shadow metrics, 180 ms cubic-bezier entrance motion, and browser-style 30 px filled dropdown triggers.
- IMAP archive and inbox restoration now validate exact mailbox bindings and Message-ID identity, use Gmail COPY semantics where appropriate, and commit confirmed post-move mailbox/UID identity.
- Calendar event editing now uses a native account dropdown with privacy-safe labels and normalizes disconnected original accounts with the original explanatory guidance.
- Compose rich-body pastes now insert plain clipboard text as in Electron, while privacy reveal preserves the editor caret and selection.
- Compose privacy now preserves a focused empty editor while typing, masks an entered link address with “Hidden. Focus to edit.” without discarding it, and restores the saved address when the field receives focus.
- Privacy mode now veils a non-empty compose body until the editor scope is focused, disables formatting while veiled, restores the same editor/caret state on reveal, and blocks veiled link insertion.
- The rich compose format bar now includes the Electron separators before link and list controls.
- Rich compose link controls now use the Electron ordering and Add link/Cancel link semantics, validate with the original error copy, submit with Enter and close with Escape without altering the body.
- Attachment rows now use the original attachment numbering/fallback names, ceil-KB sizes, estimate markers, unavailable explanations and 25 MiB provider-limit copy.
- Clicking Download for a provider-held attachment now chooses the native destination once, retrieves the provider bytes, rebinds the encrypted cache copy and writes the selected file without a second click.
- Reader attachment downloads now expose loading state and cancellation. Cancellation is cooperative and prevents downloaded bytes from being cached or rebound; Gmail network futures are dropped promptly, while blocking IMAP sockets can still finish in the background before being discarded.
- Image attachments now expose Preview/Hide preview in the reader. Previews are provider/store-identity checked, limited to the original image MIME types and 512 KiB cap, rendered through the existing memory-only image pipeline, carry the privacy warning, and are discarded when privacy mode changes.
- IMAP attachments can now be retrieved through mailbox/UID/envelope/bodystructure validation and MIME transfer decoding, then pass the same size/source-hash checks and encrypted rebind flow as Gmail. Retrieval remains memory-buffered rather than stream/cancel-exact.
- Oversized IMAP messages are now synchronized from bounded envelope/bodystructure metadata instead of being downloaded wholesale and then dropped: unavailable bodies are explicit, and MIME part locators preserve estimated size, sanitized names and stable account/remote/part identities for later retrieval.
- The Gmail label filter is now available in the ordinary inbox rail beside the inbox category tabs, so it no longer disappears whenever the Electron-style inbox tabs replace the generic mail summary controls.
- Gmail attachments whose bytes were not imported can now be retrieved through provider-validated identity checks, stored as encrypted upload chunks and rebound to the exact unchanged cached message before download. The reader exposes retrieval for unavailable attachments and saves cached/uploaded attachment bytes through the native save dialog; IMAP retrieval, previewing, busy cancellation and the exact browser download interaction remain incomplete.
- Oversized Gmail messages now fall back to bounded metadata recovery instead of disappearing from sync: headers, dates, labels and exact Google attachment locators are preserved, the oversized body is explicitly marked unavailable, and attachment metadata remains encrypted for later retrieval. IMAP oversized-message recovery and attachment download retrieval remain unavailable.
- Stale cached Google Calendar events now remain visible while their stale-cache warning is shown, matching the Electron fallback instead of disappearing after a failed refresh.
- Archived Gmail and IMAP mail can now be restored to the inbox through provider-backed moves/label restoration instead of refusing the action; local restoration is committed only after the provider succeeds and cached mailbox identity is cleared like Electron.
- Gmail custom labels now synchronize into encrypted local state, use their account-specific display names in the reader, and can be edited from a Gmail-label dialog. Label writes validate Gmail account ownership and cached custom-label membership, remove stale custom labels through the provider with the original 100-removal bound, and locally apply only the provider-confirmed label set. The mail list also exposes an account-scoped Gmail label filter.
- Local calendar events can now be created on Google with attendee notification and Meet conference creation. The port persists a deterministic operation before the external insert, blocks changed or repeated inputs, requires explicit reconciliation after uncertain outcomes, validates Google’s returned event, and updates only cached encrypted calendar windows.
- Cached Google events now expose direct Accept/Maybe/Decline actions whenever calendar access is connected. These writes use caller-generated request identities, reject repeated identities with different details, persist uncertain outcomes before external submission, require explicit reconciliation, and update cached Google events only after validated responses. Google meeting creation remains unavailable.
- Calendar invitations that uniquely match a synchronized Google event can now RSVP directly on Google. Writes validate source, account, event, attendee and revision identity; persist uncertain outcomes before any retry; support explicit reconciliation; update only encrypted cached windows; and never create a local RSVP draft automatically. Direct cached-event RSVP actions and Google meeting creation remain unavailable.
- Google Calendar read sync is now available for connected Gmail accounts from Calendar. Sync uses the selected month, Google-selected or saved calendar choices (up to 20), bounded paginated API reads and strict event validation, then caches read-only events in encrypted storage with six-window retention, stale/error marking and reconnect/account-change invalidation. Google event writes and invitation reconciliation remain unavailable. Google calendar selections are local-only, invalidate cached windows and require another sync.
- Google Calendar access can now be connected or reconnected for Gmail accounts from Calendar. Google sign-in requests the original calendar/free-busy scopes only for calendar reconsent, records revoked or missing calendar consent without discarding saved calendar choices, and removes that access state with the account. Calendar synchronization and Google event writes remain unavailable.
- Ordinary local calendar events can now be created, edited and deleted through a native event dialog, and “Schedule meeting” from mail is connected. The form validates the same title, timing, attendee, meeting-link, account and source-mail contracts as Electron, uses stable creation ids, preserves invited-event account restrictions, confirms deletion with the original no-cancellation warning, preserves event duration when a valid start changes, uses a multiline notes editor, and records attendees locally without sending invitations.
- Local organizer events now expose invitation and cancellation draft preparation in the calendar agenda. Preparation is revision- and idempotency-bound, excludes the organizer from recipients, preserves the original invitation/cancellation subject and body format, updates the event identity and sequence atomically, and uses the same strict send-time calendar validation as RSVP drafts.
- Calendar invitations are now parsed from inbound `text/calendar` MIME parts using the conservative single-event iCalendar contract (including modern time-zone resolution and explicit ambiguous/nonexistent-time rejection), and reviewed invitation drafts now send a generated `invitation.ics` calendar part only after validating the current draft, event revision, source fingerprint, recipients and account identity.
- Calendar invitations now expose local RSVP and cancellation/reply application actions in the reader: identity and fingerprint checks are enforced, existing events require explicit unverified-sender review, RSVP preparation is idempotent and creates the matching local event plus reply draft, and cancellation/reply application updates the unique matching event.
- About storage copy now exactly reflects whether the profile is protected by system credential encryption or the weaker Linux local-key/file-permission fallback.
- Workspace backup contents are now collapsed behind the original “Backup contents” disclosure instead of always occupying the About/backup settings page.
- In-app-only system notification sound now produces a short native fallback tone when desktop notifications are disabled, instead of being silent; desktop notifications still use the operating-system notification sound.
- About settings now use the original sync, closing, notification, archive, snooze and disconnect explanations, removing stale native-shell wording that incorrectly said notification scheduling was unavailable.
- AI and agent settings now keep low-level MCP connection controls behind the original collapsed “Connection controls” disclosure instead of always showing endpoint and token management beside assistant setup.
- Sorting and connection settings now mirror the Electron disclosure behavior more closely: sorting details are collapsed behind a summary, autopilot precedes sender rules, rule rows use the original destination/provenance/relevance wording, and Google setup plus sorting keys are hidden until their details row is opened.
- Account disconnection now uses a blocking modal confirmation with the original privacy-safe warning copy instead of expanding an inline panel, while still avoiding optimistic removal before the backend accepts the command.
- Sidebar navigation groups now mirror the Electron source-list structure more closely: compose and sections use the original spacing, sticky opaque fold headings use the final 12px semibold sentence-case style, selected rows use the asymmetric accent wash and inset border, and count pills use the accent-soft treatment including zero-count drafts.
- Accounts settings now use the original connected/connect group structure, provider-mark rows, privacy-safe fixed status copy, duplicate account labels and link-style Rename / Retry connection / Disconnect actions plus inline provider choices; sidebar attention counts also match the Electron rule that cleanup warnings alone do not count as attention.
### Added

- The native Rust/Rune client now implements the audited mailbox, reader, composer, workspace, settings, dialog and menu behavior much more closely, including collision-resistant multi-account selection, strict send admission, validated mail content, encrypted compose/privacy/account preferences, and safer storage, synchronization, backup, MCP and assistant-proposal boundaries.
- Inbox autopilot can automatically mark new lowest-relevance newsletters and promotions handled, with optional Social, Transactions and Updates categories. It is off by default, skips the first mailbox import, protects Primary, important, pinned, security, ruled and correspondent mail, and leaves provider read/archive state unchanged so mail can return from Handled.
- Settings → MCP can copy the bearer token or regenerate it through a backend-owned clipboard handoff that expires after 90 seconds; tokens are never rendered. Settings → AI and agents manages agent grants (name, account scopes, 15 tool scopes) with create, edit, revoke and secure token rotation.
- The composer now supports rich message formatting in the native shell: bold, italic, underline, links, bullet and numbered lists, quotes, canonical sanitized HTML persistence, derived plain-text alternatives, multipart HTML sending and validation of stored formatted drafts. Formatting uses the original allowlist and size/complexity limits, while programmatic signatures and templates preserve unaffected formatting where possible.
- Favicon fallback misses are now cached for the same five-minute retry window as the Electron service, avoiding repeated decorative favicon requests for domains without an icon.
- Favicon fallback now follows the Electron resource contract more closely: five-minute byte-bounded positive and negative memory caches, per-domain request coalescing with a bounded pending set, four active requests and a bounded queue, strict image MIME validation, private cache-file permissions, expired-disk fallback after failed refreshes, and registry/BIMI precedence over cached favicons.
- Registry/BIMI sender-logo resolution now also coalesces concurrent per-domain work behind the original bounded pending set, four active requests and bounded waiting queue, so duplicate or excessive decorative lookups fail or share work like the Electron service; initial registry downloads are also shared per profile instead of duplicated.
- Cached sender-logo registries now use their stored fetch timestamp rather than file modification time for the three-day refresh decision, while still allowing stale registries as offline fallback, and per-profile registry memory is bounded to the original four profiles.
- Cached favicon metadata now requires the original canonical base64 byte-size contract as well as a strict image MIME type before any cached bytes are trusted.
- Custom theme import now accepts pasted theme JSON as well as a chosen JSON file; file selection fills the import editor for review, files over 64 KB are rejected before parsing, and imports receive unique names before becoming the active theme.
- Duplicating a custom theme now opens a review editor instead of saving immediately, and deleting the active custom theme restores the Graphite fallback like the Electron client.
- Appearance controls now use the Electron ordering and labels for mode, transparency, viewport edges, reading layout and reader-toolbar choices.
- Interaction settings now use the Electron labels and gesture guidance for opening mail and phone mail gestures.
- Desktop new-mail notifications now play the system sound only for the first message in each batch, matching the Electron notification batching contract.
- Notification clicks now show and focus the native window through the platform activation-token path, including Windows notification links after relaunch, and the app keeps the original single-instance handoff behavior.
- Preview notification now reveals the original inline sample-text and delivery/detail summary only after a preview is requested.
- Changing notification delivery, content, sound or privacy preferences now dismisses already posted desktop notifications like the Electron notification service.
- Starting the default encrypted profile now performs the one-time legacy “Aggregate Mail” data migration before opening storage, carrying only the original mail store, settings environment and local state entries with the existing no-overwrite safeguards.
- Appearance settings now present built-in and custom themes in the Electron-style preview radio grid, including custom palette previews and wrapping arrow/Home/End keyboard selection.
- Theme choice cards now use the settings-specific compact preview dimensions, eight-point spacing, padded radio frames and accent-soft selected treatment from the Electron settings stylesheet.
- Accent choices now use the Electron radio semantics, compact circular swatches, spacing, label and two-part selected ring.
- Reading-pane layout choices now include the Electron split/full mockup glyphs, compact segmented styling and wrapping radio keyboard selection.
- Closing the native window now always keeps the app running in the background like the Electron shell; macOS has no status-bar tray, while Windows/Linux use the tray only to reopen or explicitly quit. The non-original tray toggle was removed, and accent choices now include Pink in the original order.
- The Windows/Linux status-bar tray now uses the application artwork resized like the Electron tray rather than a solid placeholder color.
- Inactive drawn window-control dots now use the original theme-dependent inactive color tokens.
- Drawn window-control dots now carry the original half-point inner edge.
- Window-control groups now keep the original header gaps and outer margins.
- Sidebar account rows now use the original provider brand marks, single-line labels, exact row metrics, status markers and account-footer ordering/appearance; the navigation column also matches the original scrolling compose control, group spacing, section headings and sync/settings footer layout more closely.
- Account warning buttons now sit beside their rows as separate controls, open the exact account row in Settings for focus, and sidebar fold chevrons appear on hover or keyboard focus like the Electron rail.
- Appearance settings now include the Electron window-controls choices on Windows/Linux: drawn macOS-style close/minimize/maximize controls on either side or system caption buttons. The native shell uses a 52-point draggable titlebar, reserves the correct caption insets, updates button labels for maximized windows and follows the system reduced-motion setting rather than a non-original manual switch; the non-original appearance sliders for text size and motion were removed while the original keyboard text-size shortcuts remain.
- Theme-library editing, duplication, export and deletion now operate on the selected custom theme instead of duplicating every saved theme in a separate list.
- Notification sanitization now applies the original UTF-16 code-unit truncation limits, including astral-character edge behavior.
- Custom theme creation, editing, import and deletion now use modal dialogs with selected-theme actions inside the main theme group, matching the Electron interaction structure.
- Notification settings now import and store custom WAV, MP3 or Ogg new-mail audio up to 2 MB with the original magic-byte validation, private per-profile storage, one playback per arrival batch, 30-second playback cutoff, remove/reset behavior and system-sound substitution semantics.
- Notification audio removal and reset now wait for backend confirmation before changing preferences, preserving the configured sound when removal fails and restoring defaults only after the custom file is removed.
- Sender-logo resolution now includes the domain’s own BIMI SVG between the curated theSVG registry and the favicon fallback. BIMI lookups use bounded TXT and address resolution, require public HTTPS hosts and image/svg+xml bytes, and unknown corporate domains are remembered briefly only after both the registry and BIMI produce no logo, matching the Electron retry contract.
- Settings navigation now follows the Electron section inventory, labels, grouping and order more closely: Accounts, AI and agents, Phone access, Google/connections, mail, preferences, Sender logos and About/storage. AI-agent grant management and local MCP are combined in the original AI-and-agents surface, backup controls live inside About/storage, every rail row has its leading icon, filtering searches labels plus descriptions, and Phone access reproduces the desktop app’s protected-browser-host guidance instead of presenting a fake native pairing control.
- Settings → Google and connections now implements the original combined connection form: Google OAuth client credentials plus the optional Jev decision-model provider and encrypted write-only API key in one save action. The TypeSafe, Vercel and OpenRouter choices write their exact endpoints and models, and changing providers without a replacement key clears the saved vendor key rather than sending it to another provider.
- Sender avatars now use cached company logos when available, with privacy-mode suppression, deterministic initials fallback, a Settings → Sender logos scan command, theSVG registry lookup, favicon fallback, bounded disk caching and duplicate-scan protection.
- Settings → Notifications now implements persisted in-app and desktop new-mail preferences: sender/subject/preview privacy controls, configurable position and duration, opt-in action confirmations, click-to-open behavior, a synthetic preview, privacy-safe text truncation, native operating-system notifications and first-import suppression. Custom notification audio remains disabled because native playback is not implemented.
- Settings → Appearance now includes user-authored custom themes with dark/light palette editing, live preview, validation, duplicate names prevention, a 32-theme local library, JSON import/export, and persisted selection; it also persists the theme preset, accent, backdrop and window opacity across restarts and adds a best-effort Keep running in system tray on close toggle. Settings → About reports redacted profile and key-protection diagnostics, platform details, a read-only legacy-profile summary and a manual Check for updates that verifies the GitHub release `SHA256SUMS.txt`.
- Settings → Backup now runs the encrypted workspace backup flow end to end: export collects a confirmed passphrase in secure fields with a reveal toggle and a save-file dialog, and import picks a `.emc2backup` file, previews created/app-version counts, added and skipped records, missing accounts and a SHA-256 digest, then performs a token- and digest-bound confirmed merge without contacting providers.
- CI now runs `cargo check --workspace --all-targets --locked` on Windows, and a manual release workflow builds unsigned Linux x64, Windows x64 and macOS arm64 archives with `SHA256SUMS.txt`.

### Changed
- Opening snooze for an active snooze now preloads its return time like the original.
- Opening custom snooze now focuses its date-time control like the original.
- Custom snooze date-time fields now use browser-style segment navigation, keyboard stepping, and the original current-time lower bound.
- Event end-date stepping now honors the original control range from the start date through fourteen days later.
- Mail filter popover now anchors beneath its trigger and uses the original panel dimensions, row spacing, typography, surface treatment, and reset alignment.

- Calendar event date and time fields now follow browser-style segment navigation and keyboard stepping while preserving event duration.

- Calendar event date fields now enforce the same lower date bound as the original browser date controls.

- Removed the legacy Electron, Node, React and TypeScript application stack; the Rust workspace (`crates/emc2-core`, `crates/emc2-store`, `crates/emc2-mail` and `crates/emc2-app`) is now the only desktop implementation and needs no Node or Electron runtime.
- New mail and action notifications are compact individual command cards: the newest three stay visible, additional non-error notices collect in a stacked overflow control that expands back into separate cards, and errors remain visible. Working empty states center in their pane, coverage details move behind a `?` control beside a persistent footer, and ordinary controls use one neutral color and divider grammar.

### Fixed

- The native Rust interface now uses full-width mail rows, readable primary and selected controls, clearer reader reply targeting, a decluttered composer footer, mail-only toolbar controls on mail routes, and clearer sidebar, Today and Settings hierarchy.
- Reader conversations can collapse the open message, the composer From control is a direct account menu and Send later is a floating popover, and the Electron import safeStorage and migration tests no longer depend on impossible mutation or overlong socket paths.
- The native app now uses the Emc² mark for its running windows and Windows executable icon.
- HTML mail images render as images again: remote images are fetched through the bounded public-HTTPS loader with consent and privacy controls, and embedded CID image bytes are stored encrypted for local decoding instead of appearing as `[Image: …]` text.
- With Subtle or Glass reduced to an opaque material on Windows, the Workspace, Mail and Accounts heading covers match the window frame instead of showing white strips.
- Opened mail now has a Back control at the leading edge of its toolbar. The select-all control and Today status counts align with their rows, and Today's empty reading pane no longer appears as a mismatched side strip.

## 0.2.45 - 2026-11-30

### Changed

- Mail rows are quieter: unread mail is marked by weight and ink instead of a tinted bed, row hairlines are gone, dates are never bold and subjects share one left edge in full-width rows. Beside an open message, list rows are two lines: sender, account and date, then subject with a trailing preview. The reader toolbar keeps Archive, Handled, Trash, Snooze and Reply visible and moves the other actions into a More email actions menu, with Previous, Next and Close at the right; shortcuts are unchanged. The reader keeps subject, sender and body in one centered 620px column with compact reply buttons, and Settings uses one heading, card and row grammar with a neutral section rail and a carded shortcut editor. ([#299](https://github.com/collection-of-things/emc2/pull/299))
- Handled stays visible before first use and explains its empty state; workspace, contacts, assistant and settings empty states now share one clearer treatment. ([#298](https://github.com/collection-of-things/emc2/pull/298))
- Inter Variable is bundled as the interface typeface across macOS, Windows and Linux, with platform UI fonts as fallbacks. ([#298](https://github.com/collection-of-things/emc2/pull/298))
- Settings sections are grouped more clearly, include visible descriptions and can be filtered from the section rail. ([#298](https://github.com/collection-of-things/emc2/pull/298))
- Settings uses a larger floating window, ordinary interface controls use neutral symmetric corners while the brand mark shape stays scoped to Compose, Send and sidebar selection; the desktop composer is a larger floating panel resizable from every edge and corner. The inset working viewport now follows platform window-corner conventions with a restrained application-panel cap instead of one fixed radius. ([#298](https://github.com/collection-of-things/emc2/pull/298))
- The main toolbar centers a bounded search field with search and Commands shortcuts inside it, uses compact evenly spaced controls, and gives sidebar selection a quiet accent tint. ([#298](https://github.com/collection-of-things/emc2/pull/298))
- Mail browsing uses the full viewport until a message opens; empty mail states center in the pane, row selection aligns with Select all, selection actions stay in the existing summary rail, and Inbox category names remain readable whenever the rail has room. ([#298](https://github.com/collection-of-things/emc2/pull/298))

### Fixed

- The Workspace, Mail and Accounts section headings no longer sit on a raised bar; their scroll cover matches the window frame in opaque windows and stays transparent under macOS materials. ([#297](https://github.com/collection-of-things/emc2/pull/297))

## 0.2.44 - 2026-11-28

### Added

- Nightly builds: a daily prerelease named `nightly` with Windows, macOS (Apple silicon) and Linux installers built from the `nightly` branch. Stable installs never update to it. ([#294](https://github.com/collection-of-things/emc2/pull/294))

### Changed

- The mail list and reader have a cleaner Gmail-style layout, with clearer unread state, in-row actions, a more readable message header and reply controls. New messages use a compact docked composer; replies open inline and can pop out, while phones keep the full-screen composer. ([#289](https://github.com/collection-of-things/emc2/pull/289))
- The sidebar and toolbar sit on the window frame, and mail and work views share one rounded viewport inset from the window edge; the docked composer rests on its bottom edge. Appearance can set the viewport flush against the right and bottom window edges. ([#293](https://github.com/collection-of-things/emc2/pull/293))

### Fixed

- A pinned date heading no longer highlights, shows actions for or opens the email hidden beneath it. ([#289](https://github.com/collection-of-things/emc2/pull/289))
- Marking a large selection read or unread no longer locks the app. Changes are sent to each account's provider in one request, and unrelated mail actions no longer appear to be waiting for sync. ([#290](https://github.com/collection-of-things/emc2/pull/290))

## 0.2.43 - 2026-11-25

### Added

- Mark handled takes an email out of the Inbox in Emc² only; the provider mailbox is unchanged. Handled mail is listed in the Handled view, shows who handled it and why, and Undo or Return to inbox brings it back. A new reply arrives in the Inbox as usual. ([#275](https://github.com/collection-of-things/emc2/pull/275), [#285](https://github.com/collection-of-things/emc2/pull/285))
- People you have written to stay in Primary even when their mail looks like a newsletter or promotion. Only your own Teach rule can move them. ([#275](https://github.com/collection-of-things/emc2/pull/275))
- Assistants can be granted two new permissions: Mark email handled (for example, a CI failure they already fixed) and Route senders to Inbox tabs. Both apply immediately without review, stay within the assistant's accounts, cannot demote people you have written to and cannot change your Teach rules. An assistant can change or remove only its own rules and return to the Inbox only mail it marked handled itself, and archived mail cannot be marked handled. Rules an assistant set are labelled in Settings, where you can delete them. ([#275](https://github.com/collection-of-things/emc2/pull/275), [#285](https://github.com/collection-of-things/emc2/pull/285))
- Fastmail and Yahoo show their real marks, and custom IMAP accounts with Outlook, Proton, Zoho, AOL, GMX, Yandex, Tuta, mailbox.org, HEY or Posteo addresses show that provider's mark. ([#287](https://github.com/collection-of-things/emc2/pull/287))
- Sender logos can come from the domain's own BIMI record when the brand library has no entry. ([#287](https://github.com/collection-of-things/emc2/pull/287))

### Changed

- The sidebar lists Workspace above Mail, then Accounts, with quieter section labels, tighter rows, a rounded account marker and an icon for All accounts; the Drafts icon matches the other icons. On macOS 26 the app name no longer crowds the larger window buttons. ([#276](https://github.com/collection-of-things/emc2/pull/276), [#287](https://github.com/collection-of-things/emc2/pull/287))
- Provider marks show their brand colors again, sender avatars and signature controls take the brand's asymmetric corner shape, each Inbox category tints its tab icon, and sorting reasons read as quiet chips. ([#287](https://github.com/collection-of-things/emc2/pull/287))
- Mail row dividers run the full width of the list, and date headings close with a heavier rule. ([#287](https://github.com/collection-of-things/emc2/pull/287))
- Drafts account tabs match the Inbox tabs and show each account's mark, and draft account labels sit under the recipient. ([#287](https://github.com/collection-of-things/emc2/pull/287))

### Fixed

- With Glass on macOS, mail rows, date captions and sidebar section labels no longer sit on darker or lighter bands in every theme, and Reduce transparency now gives an opaque window. ([#276](https://github.com/collection-of-things/emc2/pull/276))
- Disabled sidebar rows are no longer dimmed twice, and with Glass and Reduce transparency the sidebar section labels stay pinned while their rows scroll. ([#284](https://github.com/collection-of-things/emc2/pull/284))
- Opening and closing a new message no longer leaves a signature-only draft. ([#287](https://github.com/collection-of-things/emc2/pull/287))
- Mail row dividers stay visible while another row is hovered. ([#287](https://github.com/collection-of-things/emc2/pull/287))

## 0.2.42 - 2026-11-22

### Changed

- The mailbox puts Drafts next to Inbox and gives search, Compose, and the sidebar toggle clearer positions. The list distinguishes unread mail, the keyboard cursor, bulk selection, and the message open beside it. The reader, composer, work views, and Settings use clearer headings and consistent selection styles. ([#273](https://github.com/collection-of-things/emc2/pull/273))
- On phones, search and Commands share a row and the Inbox category picker keeps its full touch area. ([#273](https://github.com/collection-of-things/emc2/pull/273))
- New installs open on a neutral dark Graphite theme with a blue accent, app text uses the system font, compact mail rows grow to 28px and email bodies read at 15px with roomier spacing. Sender text that is too low-contrast to read is now recolored at the stricter small-text minimum. In dark mode, the email toolbar can draw the open message body on a light background, and the compose editor writes on the same light surface. The Mass theme stays available in Settings, Appearance, and existing choices are untouched. ([#272](https://github.com/collection-of-things/emc2/pull/272))

### Documentation

- Point the README and marketing website metadata to [the Cloudflare-hosted website](https://emc2.collection-of-devs.workers.dev/). ([#270](https://github.com/collection-of-things/emc2/pull/270))

## 0.2.41 - 2026-11-22

### Changed

- Images in email now load by default. A new image button beside the Privacy eye in the toolbar hides them in every email and remembers your choice, replacing the "Show images" strip above each message. ([#261](https://github.com/collection-of-things/emc2/pull/261)) While personal information is hidden, images start hidden and the same button shows them until you hide personal information again.
- The mail list runs edge to edge: the selected and hovered email fill the whole row with no gaps at the pane edges, the selection checkbox appears over the avatar when you point at a row, sender names line up with their subjects, and unread dots sit on the avatar in every layout. ([#261](https://github.com/collection-of-things/emc2/pull/261))
- Date groups, sidebar headings and counts use plain sentence-case text instead of spaced-out capitals, dividers are single lines, and sidebar icons stay quiet until selected, so the window reads calmer. ([#261](https://github.com/collection-of-things/emc2/pull/261))
- Update the desktop runtime to Electron 45 and refresh mail-provider libraries and build dependencies. ([#262](https://github.com/collection-of-things/emc2/pull/262), [#263](https://github.com/collection-of-things/emc2/pull/263), [#264](https://github.com/collection-of-things/emc2/pull/264), [#265](https://github.com/collection-of-things/emc2/pull/265), [#266](https://github.com/collection-of-things/emc2/pull/266), [#267](https://github.com/collection-of-things/emc2/pull/267), [#268](https://github.com/collection-of-things/emc2/pull/268))

### Fixed

- Recover oversized IMAP message metadata when its date is invalid, and report a missing attachment part without leaving its connection open. ([#264](https://github.com/collection-of-things/emc2/pull/264))

- With images hidden, emails keep their layout: a hidden logo keeps its own line instead of pulling the next text beside an empty box, and tracking pixels no longer leave grey specks. ([#261](https://github.com/collection-of-things/emc2/pull/261))

- Correct the corrupted small macOS app icon used in system dialogs and add Retina icon representations. Existing installations need a rebuilt app to receive the corrected artwork. ([#219](https://github.com/collection-of-things/emc2/issues/219))

## 0.2.39 - 2026-11-14

### Added

- Choose OpenRouter, Groq, Mistral or xAI when adding an assistant API key, alongside OpenAI, Anthropic and DeepSeek. Other OpenAI-compatible providers still accept a custom HTTPS endpoint and model. Setup explains that API billing is separate from chat subscriptions. ([#253](https://github.com/collection-of-things/emc2/issues/253))

### Fixed

- Fetch Sent can import recent mail from IMAP Sent folders recognized by the mail library when the server omits its Sent flag. Imports open the folder read-only and retain cached mail on failure. ([#252](https://github.com/collection-of-things/emc2/issues/252))

## 0.2.38 - 2026-11-11

### Fixed

- Scheduled-send notices now clear after successful sending, while warnings and messages needing attention remain visible. Sent receipts stay available in Scheduled. ([#249](https://github.com/collection-of-things/emc2/issues/249))
- Fetch Sent now refreshes each connected account from the combined Sent view, so recent messages can be imported without switching accounts. ([#247](https://github.com/collection-of-things/emc2/issues/247))

## 0.2.37 - 2026-11-09

### Changed

- Mail sorting no longer uses OpenAI. The OpenAI key field is gone from Settings, and a key saved by an older version is erased at startup. Local sorting and Jev sorting work as before. Agent providers you set up yourself are not affected. ([#246](https://github.com/collection-of-things/emc2/pull/246))

## 0.2.36 - 2026-11-08

### Changed

- Newsletters wider than the reader shrink to fit, down to half size. Mail that remains too wide at that limit can still scroll sideways without a visible scrollbar. ([#240](https://github.com/collection-of-things/emc2/pull/240))
- Hidden-image placeholders use a neutral grey box with a hairline outline that stays visible on light and dark sender backgrounds. ([#240](https://github.com/collection-of-things/emc2/pull/240))

### Fixed

- Prevent conflicting actions on a message while its read request is pending, while keeping unrelated mail usable. ([#239](https://github.com/collection-of-things/emc2/pull/239))
- Keep dismissed bulk action results hidden when a later mail refresh fails, including after navigation; report the refresh failure in a notification.

- Keep Drafts, compose editing and saving, Contacts, Settings and unrelated mail available while bulk or single-message actions finish. Only conflicting message actions and affected account operations wait. ([#238](https://github.com/collection-of-things/emc2/issues/238))
- Keep independent settings and accounts usable during Sent imports and settings requests. Account connection checks can continue after closing their dialog, with later errors reported in notifications. ([#238](https://github.com/collection-of-things/emc2/issues/238))
- Reduce repeated background-color processing when rendering deeply nested formatted mail. ([#238](https://github.com/collection-of-things/emc2/issues/238))

- Cloudflare website previews build the static page before uploading it and include the required preview configuration. ([#240](https://github.com/collection-of-things/emc2/pull/240))
- Mail with sender styles no longer shows its own scrollbar while images are hidden, and the reader scrolls with the pointer over the message. Styled mail now renders in the reader itself with sender rules scoped to the message ([#240](https://github.com/collection-of-things/emc2/pull/240), [ADR 0130](https://github.com/collection-of-things/emc2/blob/v0.2.36/docs/adr/0130-scoped-sender-styles-in-reader.md)).
- Hidden-image placeholders narrow with the reader the same way their images do, so showing images no longer changes the layout width. ([#240](https://github.com/collection-of-things/emc2/pull/240))

## 0.2.35 - 2026-11-07

### Added

- One Start agent button prepares replies for unread inbox mail now with the saved provider key and turns on automatic replies for new mail. It is on the Agent review page and on each assistant card; a running card shows Scan now. Replies go to Review; nothing is sent.
- Anthropic (Claude API) is a provider choice under Bring your own key.
- Approving replies the app prepared with a provider key no longer needs MCP enabled, including replies prepared before this version.

### Removed

- The Claude Code (signed in) provider added in 0.2.33. Saved Claude Code settings are removed and automatic replies for those assistants are turned off; save a provider API key instead.

## 0.2.32 - 2026-11-07

### Fixed

- Opening a message in the side-by-side reader keeps the list's selection checkboxes and current selection. Select all inside the reader still selects message text. ([#232](https://github.com/collection-of-things/emc2/issues/232))
- Rejected assistant access saves show the server error and keep the editor usable instead of requiring unknown-outcome recovery. Settings remains closable after failed or uncertain saves. ([#234](https://github.com/collection-of-things/emc2/issues/234))

## 0.2.31 - 2026-11-06

### Fixed

- Formatted mail now accounts for translucent reader backgrounds when choosing readable text colors, including dark themes. ([#223](https://github.com/collection-of-things/emc2/issues/223))

<!-- /coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:4b7469c3f8b60f3dfe3e5396aa98d6ec88fb17e764b7e74b3d0529899fc3b17d -->

- Sidebar section headings now pin beneath the brand header, and account status markers stay on their account rows with full status in their tooltips. The footer reports connections needing attention and announces status updates politely. In the phone drawer, account status buttons have wider touch targets. ([#225](https://github.com/collection-of-things/emc2/issues/225))

<!-- /coderabbit-ai-generated:v1 -->

- With mail open beside the list, Inbox categories stay on one row across the full rail instead of stacking into two rows inside the list column, so the reader keeps its space and the toolbar's view title lines up with the rows below it. When the named tabs cannot fit — a larger text scale or a narrow side-by-side window — inactive categories return to icon and count instead of wrapping, clipping or scrolling. ([#221](https://github.com/collection-of-things/emc2/issues/221))
- Mail list cards stop reserving a wide empty gutter and stop parking markers in it: the unread accent dot now badges the sender avatar's lower-right corner with a ring that follows the row's hover and selected fills, the account color dot sits centered before the account name on the metadata line, the selection gutter shrinks to the checkbox column plus a consistent gap, and narrow list columns beside the reader take the compact 24px avatar so sender names keep their room. ([#222](https://github.com/collection-of-things/emc2/issues/222))
- Newsletters no longer open with an empty band: the invisible padding senders pack after preview text collapses to one space, hidden preview text now shows as a single readable line, and any sender text written in its own background's color is re-inked to a readable dark or light. ([#223](https://github.com/collection-of-things/emc2/issues/223))
- After Show images, spacer and divider images keep the size the sender gave them instead of stretching to their natural size, so the message text no longer disappears below a large empty block. ([#224](https://github.com/collection-of-things/emc2/issues/224))

## 0.2.30 - 2026-11-06

### Added

- Assistants with a provider key now prepare reply proposals for new mail by themselves. With the switch on, the subject, sender, recipient and plain text of matching new mail go to the selected provider without a click. A switch on each assistant card turns this on or off, with options for Important only or all new mail, an instruction and a daily limit. Saving a key for the first time turns it on. Proposals still wait in the Review queue, and nothing is sent. ([#213](https://github.com/collection-of-things/emc2/pull/213))
- Emc² now tells you when a scheduled email missed its send time because the app was closed, asleep or offline. One alert gives the count and stays until you dismiss it or resolve the messages, with a matching desktop notification when those are on. Scheduled marks each one Missed with its original time. Neither alert shows a subject, address or body, and missed mail still waits for Send now, Edit, Reschedule or Discard. ([#217](https://github.com/collection-of-things/emc2/pull/217))

### Changed

- Apply the Emc² brand palette, type and shapes across the interface: the default theme becomes Mass (dark) and Lumen (light) surfaces with an Energy accent and pinned brand primary fill; Host Grotesk replaces the system UI font with Geist Mono labels and a 500 maximum weight; cards, menus and dialogs take the mark's asymmetric corner radius; New Message and Send share one flat primary control; and the mail list shows skeleton cards while loading and a designed empty state when an inbox category is clear. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Selection is now a filled state, never an outline: sidebar, settings, segmented and theme choices use the soft accent fill with its own ink; unread mail marks in the left gutter beside the pin; sorting chevrons and account dots use calmer brand-derived hues; row timestamps drop the label casing; conversation action links reveal on hover or focus; load failures get a designed error state; and the reader's empty header band and gray envelope give way to the quiet brand mark. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Mail cards are three lines: account and status lead the preview line inline and keep their own line only when no preview shows. The selected card takes a soft accent fill without a side bar, account dots use four distinct brand hues, collapsed conversation messages compress to a single line with actions on hover, secondary buttons are filled rather than outlined, and toasts drop their borders. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Card meta reads "Account · Status · preview" on one shared baseline, and the unread dot and pin track the sender line at every text size. The compose body shows only its left focus bar, the format bar uses small buttons with hairline dividers, provider glyphs render monochrome, the Commands button shows its shortcut hint, and the stray hairline under the settings dialog's history arrows is gone. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Color now carries meaning: letter avatars take one of four brand-derived tints per sender, attention reasons render as an accent pill, Gmail labels are neutral chips, and mail bodies style quotes, code and links in brand tones. The toolbar search keeps a usable width while shortcut hints yield first, search results sit under a single bar, empty statuses leave no stray separator, zero counts recede, and the Attachments heading uses the shared label style. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Post-review polish: a conversation reads its subject once at the top, the reader footer is one row of uniform links, the compose action row stays on the shared footer track, the pin moves onto the sender line beside the timestamp, and the search field caps at 480px. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Review fixes: card meta keeps the full account and status names so the preview line reads whole, row and select-all checkboxes use a stronger outline that holds 3:1 contrast in every theme, the load-failure mark carries the error colour, skeleton bars stay visible in dark themes, Offer times matches the other reader footer links, and attachment actions are quiet compact buttons. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Second review pass: the side-by-side list widens to 31vw (up to 448px), formatted-mail prose caps at 70ch while sender tables stay full width, collapsed conversation rows tighten to 30px, skeleton bars read in light themes too, the opened-mail toolbar gives Read, Track and Meeting distinct icons and divides the scheduling pair off, search results keep the select-all on one 44px header row with a quiet Fetch Sent, compose fields share one label column with Send on the form's edge, and selected cards take the small mark radius. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Third review pass: the reader shows one designed placeholder whenever no email is open while a clear or failed list centres across the whole workspace, dark read cards recede to softened inks while unread stays at full weight, label chips share a 22px pill in the small mark radius, the reader toolbar settles into 32px cells, conversation subject and rows share the 24px inset and collapsed dividers fade, every header puts the select-all on one shared selection gutter, custom themes keep a visible checkbox edge, isolated formatted mail gets the same 70ch prose measure, the Settings rail widens to 232px with 32px segmented controls and muted disabled options, error toasts take the danger tint, and the list widens with larger text up to 560px. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Fourth review pass: the list width actually follows the text-scale preference, the list header keeps a stable select-all cell and unread-dot column when mail opens, the keyboard cursor reads as an accent outline instead of a fill while the reader is empty, loading skeletons draw on the real row grid with a date stub and the reader hint reserves its line, the Settings dialog takes the large mark radius with a fading scroll edge and 32px theme buttons, the account scope pill recedes beside a selected mailbox, reader toolbar glyphs render larger in their cells, the compose envelope gets a 12px label inset on 36px rows, dark sidebar labels step down to `--nav-ink`, collapsed conversation and attachment rows tighten to 26px and 36px, and sticky date headers stay opaque over scrolling cards. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Fifth review pass: an expanded conversation header keeps only its chevron, selection note and time with the unread dot in the left gutter, card meta reads in secondary text with an 8px space before the preview, inbox tabs wrap to two named rows beside the reader with a plain muted count style, settings group headings share the rail's mono label and theme cards share one hairline frame, the connected-accounts line can wrap, card avatars scale with text, dark avatar tints gain a rose step and a lighter photon fill, the dark skeleton reads at about 1.7:1, the reader hint uses the UI font with small key chips, Reply all stands out in the quiet footer, the view title holds a fixed slot so search stays put, and File limits is 12px muted. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Sixth review pass: every card's sender shares a fixed importance-marker slot so names start at one x, the expanded conversation header folds into the sender block as a gutter chevron with the selection note beside the date, category tabs wrap only when the reader takes space with the select-all on the first row's line, empty and error states share one flat mark tile, dark dividers lose the doubled highlight, the error body loosens to 34ch at body weight, the cursor outline works at every width, the account scope reads as an accent tick, the sidebar scrolls clear of its footer, the compose From row joins the other 36px envelope rows with the saved status beside Keep draft, and the quiet disclosures use the shared chevron glyph. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Seventh review pass: the compose send bar keeps its divider and height inside the compose column so the list runs to the window bottom, the clear-inbox tile uses the shared masked glyph, the saved status is 12px muted text 20px past Keep draft, the composer's attach, format, body and Undo delay rows join the envelope's 12px inset with a divider before Delete draft, inbox tabs break three per row beside the reader, the error body widens to 40ch, reader labels render as plain muted text, gutter unread dots clear the cursor outline, and the small glyphs — provider marks, importance marker and pin, search glass and row checkboxes — follow the text scale like the nav icons. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Eighth review pass: inbox tabs shrink their names instead of crossing the list edge beside the reader, the collapsed conversation chevron rides the same gutter x and its names the same sender x as the expanded message with the unread dot centred in the avatar slot, the selection note is accent text, the load error stays on one balanced line, card avatars and the remaining dots scale with text, the sidebar scroll region clears its footer, the compose envelope and body take the small mark radius, zero counts hide in the sidebar, the category picker sizes to its content, and the sticky date header covers the row band under it. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Sender colors can no longer hide code text: isolated and inline code blocks always paint the veil-safe code ink, descendant foregrounds and backgrounds are cleared inside code, and links and quotes inside code take the code ink with links keeping their underline, so custom palettes cannot render code invisible on its own surface. ([#218](https://github.com/collection-of-things/emc2/pull/218))
- Compact density now compresses the list beside the reader: cards become two 48px lines (sender and subject, with the account and status trailing the subject inline) instead of staying at comfortable height. Switching density keeps keyboard focus on a focused private-subject reveal control beside the reader, and on its message row at full width. ([#218](https://github.com/collection-of-things/emc2/pull/218))

### Fixed

- Report when saving the first provider key cannot turn on automatic replies, so setup does not silently leave reply proposals disabled. ([#215](https://github.com/collection-of-things/emc2/pull/215))

- Search finds what you type. A short word such as a sender name no longer matches almost every email: one-typo matching made "ando" match "and" and "skip" match "ship" and "slip". Words now match exactly first; close spellings are used only when nothing matches exactly, and the list says so. CLI and MCP `--syntax app` follow the same rule. ([#212](https://github.com/collection-of-things/emc2/pull/212))
- Plain-text replies no longer show raw `>` quote lines: quoted history renders as nested blocks collapsed behind a Show quoted text button, wrapped quote lines rejoin, and collapsed conversation rows preview only the reply text without signatures or "On … wrote:" lines. ([#211](https://github.com/collection-of-things/emc2/issues/211))

## 0.2.29 - 2026-11-03

### Fixed

- Show images now loads images whose host refuses to display them on other sites, such as the Claude Duet welcome email, by retrying them once through the mail service instead of leaving grey placeholders. ([#209](https://github.com/collection-of-things/emc2/pull/209))

## 0.2.28 - 2026-11-03

### Added

- Settings > Privacy lists names to always hide and names to keep visible, and shows the names Emc² learned from your mail with a Keep visible action. The lists stay in encrypted storage. ([#207](https://github.com/collection-of-things/emc2/pull/207))

### Fixed

- Align Offer times with the other reader actions, matching their text size and removing its surrounding borders and extra spacing while preserving the keyboard focus ring. ([#199](https://github.com/collection-of-things/emc2/issues/199))
- Keep business sender names such as Kickstarter visible while personal information is hidden, and load their images and links after Show images instead of grey placeholders. ([#207](https://github.com/collection-of-things/emc2/pull/207))
- Hide your own name in mail whose headers omit it, using names learned from all cached mail and your Sent From name, and hide US-style postal addresses. ([#207](https://github.com/collection-of-things/emc2/pull/207))

## 0.2.27 - 2026-11-02

### Fixed

- Hide correspondent names and custom account labels while personal information is hidden: the sender and every To/Cc display name of the shown message are masked on per-message surfaces, accounts show neutral `Account N · Provider` labels, avatars drop provider logos whose URLs expose sender domains, compose To/Cc/Bcc, Subject and body values hide until focused, a masked invalid recipient still fails send validation, and a selected work item's detail adopts its source message's privacy context. ([#191](https://github.com/collection-of-things/emc2/issues/191))
- Keep website brand masks visible in forced-colors mode and check generated icons before release builds. The check compares decoded pixels, so encoder differences between platforms do not block a release. Clarify reply-draft approval, token privacy, browser setup, sender-logo lookups and platform storage in the guides. ([#197](https://github.com/collection-of-things/emc2/pull/197))
- Render desktop and browser icons from vector artwork at each size, smoothing jagged logo edges and keeping Windows installer icons sharp across display sizes. ([#197](https://github.com/collection-of-things/emc2/pull/197))

### Changed

- Introduce Emc² with coloured brand artwork, a short product overview and a compact installation guide in the README. Detailed instructions now live in topic guides for accounts, daily mail, browser access, AI, backups and development. ([#197](https://github.com/collection-of-things/emc2/pull/197))
- Use the brand logo across the website header, footer and inbox demo, with matching website icons. ([#197](https://github.com/collection-of-things/emc2/pull/197))
- Open the Commands dialog instantly, collapse the sidebar on the documented spring curve, and remove unused entrance animations. ([#197](https://github.com/collection-of-things/emc2/pull/197))

## 0.2.26 - 2026-11-02

### Added

- Mask account emails, participant names, email addresses, Message-IDs and thread gap references in CLI and MCP mail output with `--redact` and `redact: true`, guarded by version 1 `capabilities.redaction` so older apps fail closed instead of ignoring redaction. ([#193](https://github.com/collection-of-things/emc2/issues/193))
- Repeating a contact import now previews new, changed-name, unchanged and missing-from-the-file counts, and can update changed saved names through an explicit per-import choice. Import still never removes contacts. ([#192](https://github.com/collection-of-things/emc2/issues/192))

### Changed

- Remove the sidebar toggle from the sidebar header. Hide or show the sidebar with the `[` shortcut (customizable in Keyboard and mouse) or the Show / hide sidebar command; the toolbar keeps a Show sidebar button while the sidebar is hidden. ([#196](https://github.com/collection-of-things/emc2/issues/196))

## 0.2.25 - 2026-11-01

### Changed

- Add the Emc² brand mark as `public/favicon.png`. ([#195](https://github.com/collection-of-things/emc2/pull/195))

## 0.2.24 - 2026-11-01

### Security

- Bound mail formatting and IMAP search processing, reuse conversation work during agent review, and keep notification refreshes independent of message body size. ([#181](https://github.com/collection-of-things/emc2/pull/181))
- Require confirmed IMAP identities for archived-message changes, encrypted remote sorting connections, and safe provider/credential pairing. ([#181](https://github.com/collection-of-things/emc2/pull/181))
- Review unverified calendar changes against the existing event. Restored drafts must be prepared again before sending calendar data. PDFs remain available to download; in-app PDF preview is disabled until it has a memory bound. ([#181](https://github.com/collection-of-things/emc2/pull/181))
- Keep Android mail parsing and TLS checks bounded and fail closed, and protect Send confirmation from screen capture. Isolate bootstrap benchmark authentication and provider settings. ([#181](https://github.com/collection-of-things/emc2/pull/181))
- Validate decision-model keys as one pair with the effective provider, resolve backup account prefixes in a single bounded pass, and keep inbox classification linear on hostile subjects. Android now rejects mailbox counts and literal announcements before JavaMail allocates for them. ([#189](https://github.com/collection-of-things/emc2/pull/189))

### Added

- On phones, swipe a mail row left to archive, right to toggle read/unread, or hold to select. Mail gestures have their own switch in Keyboard and mouse settings; swipe actions pause during bulk selection. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Connect a phone to a headless host with `npm run phone:link`: open the private one-time link and save a passkey without a second host-screen approval. Existing QR pairing still requires matching-code approval. ([#187](https://github.com/collection-of-things/emc2/pull/187))

### Changed

- Use the closing brand image for website link previews, replacing the old inbox screenshot with the Emc² logo and “Email at the speed of light. Inbox, weightless.” ([#190](https://github.com/collection-of-things/emc2/pull/190))
- On phones, swipe right for Back and left for Forward, or swipe a notification to dismiss it. Turn navigation swipes off in Keyboard and mouse settings. Scrolling, zoom, form controls and browser edge gestures retain their normal behavior. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Remove repeated page descriptions and form coaching. Search options opens help and older-mail search on demand; operation errors and results use the notification stack. Browser notifications can chime after interaction and respect Sound off. Approval and recovery controls remain available. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Choose a full-width reader toolbar in Appearance: combine categories and action icons, show actions only, or keep two rows. The choice is saved and works in narrow windows too. Inactive Inbox tabs show their icon and unread count; the active tab keeps its full name. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Use the full Emc² logo, including its symbol, in the sidebar and sign-in pages, with matching app icons for browser shortcuts and desktop icon formats. Light and dark logos follow the interface appearance. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Fit mail cards and notifications to their visible details, tighten Today, Projects, drafts and Settings spacing, and keep short confirmation messages and Undo together. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Keep the view name and search together in a compact toolbar, align sync status and Settings in the sidebar footer, and give calendar events more room beside a smaller month navigator. Dates show the full scheduled count and title-only previews; times and every entry remain available in the larger day list. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Bring the frontend rebuild layout to the current app: Workspace-first navigation with an account footer, source icons, a compact breadcrumb band, inset mail and draft previews, and document surfaces across reading, work, Calendar, Contacts and Settings. Comfortable mail cards keep their measured scrolling at every width; compact density remains available. Keep dark selection and scrolling date headings readable, preserve compact selection spacing, and open Accounts from the footer. The empty-account footer announces Connect an account. Keep current mail actions, rich drafts, attachments, scheduled sending and protected browser access. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Rebuild the marketing site as a static Astro page, replacing the Lakebed capsule. It leads with a working demo inbox over a public-domain painting, then a keyboard command demo, interface crops, privacy cards, a comparison with Thunderbird, Mailspring and Spark, per-platform downloads and an FAQ. Download buttons link the exact installer for the visitor's system with its size and SHA-256 checksum from the latest release. Star and download counts load in the browser from the public GitHub API and stay hidden when unavailable. The header and footer link both GitHub and git.cafe. Any static host can serve the build. ([#184](https://github.com/collection-of-things/emc2/pull/184))
- Count marketing-site page views with Vercel Web Analytics, which sets no cookies and reports only from a Vercel deployment with Analytics enabled. The desktop app still sends no telemetry. ([#184](https://github.com/collection-of-things/emc2/pull/184))
- Give the marketing site light and dark themes. It follows the system setting until the visitor picks one with the header toggle, which is remembered. The dark theme is neutral black with white text, the demo inbox switches to the app's dark scheme, and each painting swaps to a public-domain night counterpart. ([#184](https://github.com/collection-of-things/emc2/pull/184))

### Fixed

- Keep phone Contacts navigation compact, preserve horizontal Settings switches and round accent choices, and separate Agent review controls so they do not overlap. Move review guidance, connection setup, file limits and undo explanations into optional help; omit attachment counts on empty drafts. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Center selection checkboxes within mail cards and wrap bulk counts, sync waits and actions to keep every control reachable. Sent-only selections show only Pin, Unpin and Move to Trash. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Give phone and tablet mail the available reading width, keep every Inbox category reachable through a compact picker, and use readable cards in both density settings. Phone cards use smaller outer gaps without shifting text during selection. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Accept fresh phone setup links in an already open pairing tab, resume approval after browser history restores the page, and keep late responses from disabling the current invitation. Connection errors no longer claim that another setup is waiting. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Preserve mail-list scroll during background content updates, keep bulk controls reachable with larger text, and prevent unread dots from covering timestamps. Headless setup accepts trailing-slash host URLs, avoids loading profile data and explains sync/update waits. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Keep mail text aligned when selection checkboxes disappear, avoid scanning the mailbox again on each selection, show sync waits beside the selected count, and inset the Projects empty message. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Load the phone sign-in and pairing controls when the browser app is installed beneath a hidden directory. ([#187](https://github.com/collection-of-things/emc2/pull/187))

- Delete saved drafts without waiting for a full mail-cache scan. Unused attachments still count toward storage limits until cleanup, normally during the daily idle inventory; compact storage to reclaim them sooner. ([#180](https://github.com/collection-of-things/emc2/issues/180))
- Keep the marketing site's feature demo windows inside their panel on phones instead of cutting off the left edge, and lighten the site's rendering: paintings render at no more than one device pixel, stay still on touch screens and narrow windows, and the canvases no longer keep a copy of each frame. ([#190](https://github.com/collection-of-things/emc2/pull/190))

## 0.2.23 - 2026-10-30

### Added

- Search cached mail from the CLI and MCP with the app's field, phrase, exclusion,
  read-state and date syntax. Filter local pins and inspect snooze return times;
  the CLI rejects unsupported options on older apps to prevent silently widened results. ([#175](https://github.com/collection-of-things/emc2/issues/175))
- Prepare reviewed CLI draft proposals with multiple To recipients and Bcc.
  Approval preserves the recipients in editable Drafts and never sends mail. ([#175](https://github.com/collection-of-things/emc2/issues/175))

### Changed

- Read mail full width like Gmail: the subject, sender, labels and formatted body span the reader instead of a centered 820px column, so sender-centered tables stay centered on wide panes.
- Replace Size rows by importance with a small filled importance marker before the sender on high-relevance mail, in the sorting-reason color. Every row keeps one height in each density.
- The sidebar lists Mail views before Workspace views.
- Category tabs and bulk selection share one rail with a select-all checkbox.
- The conversation reader hides its coverage notes behind a disclosure and shows single emails without thread chrome, apart from Gmail's Load full conversation link.

### Fixed

- Keep mail selection checkboxes and Select all usable while mail syncs; bulk actions wait for sync and say so. ([#178](https://github.com/collection-of-things/emc2/pull/178))

- Show only applicable mail-row hover actions, in the reader toolbar's order: Archive or Move to Inbox, Snooze, Trash, Reply, read state and Pin. ([#178](https://github.com/collection-of-things/emc2/pull/178))

- Identify malformed MCP app queries with a stable validation code and guidance
  to check quotes, fields and dates. ([#175](https://github.com/collection-of-things/emc2/issues/175))

- Bound PDF preview parsing and page rendering with a worker budget so a stalled or malicious file cannot pin the renderer. ([#167](https://github.com/collection-of-things/emc2/pull/167))

- Make reply-prefix stripping, notification tag removal, message preview markers, inline style checks, inbox code detection, sorting phrases, privacy name hiding, contact import validation, compose list conversion and workspace backup account matching linear or bounded on untrusted input. ([#167](https://github.com/collection-of-things/emc2/pull/167))

- Resolve agent provider hosts once and pin the connection to a validated public address so DNS changes cannot redirect API keys to private addresses. Never send a saved decision-provider key to a different provider; the key is cleared when the provider changes. ([#167](https://github.com/collection-of-things/emc2/pull/167))

- Answer IMAP flag and label questions from summary metadata instead of reopening encrypted records, cap IMAP search result counts, reuse the confirmed archive-move binding for archived actions, require an independent date and subject match for recovered archived mail before a destructive move, and refuse Archive when the server cannot confirm a MOVE. ([#167](https://github.com/collection-of-things/emc2/pull/167))

- Verify the live MCP endpoint the app reports before copying an OpenCode configuration, and keep provider credentials out of isolated test and benchmark processes. ([#167](https://github.com/collection-of-things/emc2/pull/167))

- On Android, verify TLS certificate hostnames with the platform's strict single-label wildcard rules before credentials are sent, reject oversized IMAP literal announcements (without misreading message content as one) and MIME boundary declarations before allocation, and keep the send-confirmation recipient off screenshots. ([#167](https://github.com/collection-of-things/emc2/pull/167))

- Preserve bounded partial IMAP search results and allow recovery of an unbound archived message when its subject matches and its envelope date is absent; a present date must match. Privacy mode hides the whole text when there are more names, or longer names, than its bounded matcher covers, instead of leaving them visible. ([#167](https://github.com/collection-of-things/emc2/pull/167))
- Pin and unpin a message without waiting for an ongoing mail sync to finish ([#171](https://github.com/collection-of-things/emc2/issues/171)).
- Complete a task from its Today or Projects checkbox, or from its details in Calendar and the other work views, preserving unfinished project decisions, save recovery and focus when returning from tasks or source emails ([#172](https://github.com/collection-of-things/emc2/issues/172)).
- Align the bulk-select checkbox with the row contents and keep the unread dot clear beside it, on both wide rows and side-by-side cards.
- Keep the toolbar update control clear of the privacy button beside drawn right-side window controls.

## 0.2.22 - 2026-10-30

### Fixed

- Fix "Unexpected end of JSON input" when loading large cached-mail snapshots in clients that decode only the first gzip member of a compressed response ([#168](https://github.com/collection-of-things/emc2/pull/168)).

## 0.2.21 - 2026-10-29

### Changed

- Pull requests now get typecheck and test CI automatically, without a `ci` label. Documentation-only changes are skipped, and the monthly run cap applies again only if the repository becomes private ([ADR 0105](docs/adr/0105-automatic-public-pr-ci.md)).

### Fixed

- Open cached conversations without decoding unrelated message bodies, and compress large cached-mail snapshots to reduce startup transfer time in the browser and desktop ([#164](https://github.com/collection-of-things/emc2/issues/164)).

- Avoid overlapping browser session checks and allow slow private connections more time to verify access. Origin failures now return readable API errors instead of JSON parsing errors ([#160](https://github.com/collection-of-things/emc2/issues/160)).

## 0.2.20 - 2026-10-28

### Fixed

- Keep isolated formatted email at the full available message width after mounting, instead of applying the narrower plain-text line limit ([#157](https://github.com/collection-of-things/emc2/pull/157)).

### Documentation

- Update the MIT license attribution.

## 0.2.19 - 2026-10-28

### Added

- Support 20 outgoing attachments and 25 MiB total through raw local uploads and encrypted attachment references. Keep small legacy drafts readable, stream referenced messages with provider size preflight, and preserve bytes for drafts and uncertain sends.
- Offer cancellable, bounded Gmail and IMAP part downloads for large received attachments. Keep automatic imports small and distinguish unparsed bodies from files not downloaded yet. IMAP accounts still save the exact sent message to Sent, without Bcc.
- Include uploaded draft attachments in encrypted workspace backups and restore new account-bound references atomically. The encrypted backup limit is 128 MiB ([#86](https://github.com/collection-of-things/emc2/issues/86), [#87](https://github.com/collection-of-things/emc2/issues/87)).
- Back up local workspace data in a passphrase-encrypted file and preview a merge before restoring. Existing records are preserved; credentials and cached mail bodies are excluded ([#86](https://github.com/collection-of-things/emc2/issues/86)).
- About and storage shows the running version and update status. Browser sessions show a short build ID and can check whether they match the host; desktop sessions use the existing stable-release checker ([#143](https://github.com/collection-of-things/emc2/issues/143)).
- Linux web hosting can stage and verify published stable releases, drain before switching, and restore the previous compatible build after failed startup. Failed releases require an explicit retry. Service and timer templates are provided; operators enable deployments explicitly ([#109](https://github.com/collection-of-things/emc2/issues/109)).

### Fixed

- Treat attachment admission refusal as a known pre-submission failure and release scheduled attachment holds.
- Reject workspace exports with unrecoverable removed-account references and enforce destination draft/template limits before backup previews and imports.
- Restore visible shared-button styling for custom-theme actions, including Create theme and Import theme.
- Give Projects, Agent review and All cached distinct sidebar icons so they are easier to distinguish from Contacts, Inbox and Drafts.
- Allow macOS updates from a read-only launch copy when exactly one canonical, writable Applications installation matches the running bundle. Recheck its digest before replacement without changing quarantine or Gatekeeper.
- Preserve sender foreground contrast, live text-size preference changes and configured Enter shortcuts inside isolated email content.
- Preserve supported sender colors, class-based columns and responsive width rules in an isolated email document. Scripts, remote styles and fonts remain blocked; privacy and per-opening image consent still apply ([#135](https://github.com/collection-of-things/emc2/issues/135)).

### Documentation

- Clarify canonical contribution targets, stack dependencies, latest-target rebases,
  verification and review identities, and completion comments with reciprocal fix
  links across GitHub and git.cafe. Repository contribution procedures take
  precedence over generic personal skill defaults.
- Add README instructions for saved search views, Contacts imports and reviewed unsubscribe actions, and update the product capability summary.

## 0.2.18 - 2026-10-28

### Added

- Save cached-mail searches and filters as encrypted named views. Open, rename or delete them from Commands; reopening restores the account, mailbox, query, filters and sort. Names and unfocused search text stay hidden in privacy mode ([#57](https://git.cafe/collection-of-devs/aggregate-mail/issues/57)).
- Review sender-provided unsubscribe destinations in the reader. Confirm a direct HTTPS request, prepare a normal mailto draft, or check and open a manual link in the system browser. Unsafe destinations are refused, and nothing unsubscribes automatically ([#58](https://git.cafe/collection-of-devs/aggregate-mail/issues/58)).

- Open Contacts from the sidebar, find saved people or recent recipients, and import Google, Yahoo, Outlook-compatible CSV or UTF-8 vCard exports. Preview before saving; existing contacts stay intact and imported addresses appear in recipient suggestions. No developer account or paid service is required ([#138](https://github.com/collection-of-things/emc2/issues/138)).

### Changed

- A single email opens without a duplicate conversation heading; message actions and errors remain available ([#138](https://github.com/collection-of-things/emc2/issues/138)).

### Fixed

- Keep conversation history diagnostics in collapsed details, space message headers into readable rows, and show one applicable read-state action in each mail row ([#138](https://github.com/collection-of-things/emc2/issues/138)).
- Remember paired browsers across idle time, tab closes and host restarts. Retry temporary outages without discarding drafts or requiring another unlock. Keep explicit Lock and Remove device controls.
- Guide phone setup with styled sign-in and pairing pages, phone-initiated requests, QR or direct setup links, reload-safe approval and clear recovery instructions. Keep unopened invitations limited to two minutes and allow ten minutes to finish a claimed setup.

## 0.2.17 - 2026-10-27

### Added

- Schedule sends for tomorrow morning, Monday morning or a custom local time. Review, edit, cancel or reschedule them in Scheduled; missed or uncertain sends are never retried automatically ([#60](https://github.com/collection-of-things/emc2/issues/60)).

- Add Undo send with an encrypted outbox and a composer delay control. Recover pending mail for review after restart or sleep; never retry an uncertain submission automatically ([#55](https://github.com/collection-of-things/emc2/issues/55)).
- Forward cached mail as plain text, address multiple To recipients and add Bcc, with encrypted draft recovery and explicit attachment omissions ([#51](https://github.com/collection-of-things/emc2/issues/51)).
- Read cached conversations inline, expand individual messages and choose an explicit message for actions. Keep history gaps visible and remote images blocked until activated for each opening. [#54](https://github.com/collection-of-things/emc2/issues/54)

- Undo single-message Pin/Unpin and Snooze/Return from the confirmation or Commands. Changed mail is protected from stale Undo. [#69](https://github.com/collection-of-things/emc2/issues/69)

- Select messages across accounts and triage up to 200 at once, with per-message outcomes and confirmed Trash. Ctrl/Cmd+A selects the current filtered list. [#52](https://github.com/collection-of-things/emc2/issues/52)

- Mark mail unread or move archived mail back to Inbox from message actions, Commands or customizable shortcuts. [#53](https://github.com/collection-of-things/emc2/issues/53)

### Changed

- Choose Comfortable or Compact spacing in Appearance. Settings, Commands and the density shortcut share a saved value; changing spacing or text size keeps the selected row visible. [#64](https://github.com/collection-of-things/emc2/issues/64)

- Open account Settings from readable keyboard-accessible warnings. Account status uses fixed safe messages and keeps Retry connection explicit. [#63](https://github.com/collection-of-things/emc2/issues/63)

- Show exact cached-search filters and sort order. Empty results can widen the search without losing the query or account; Back restores the previous scope. [#61](https://github.com/collection-of-things/emc2/issues/61)

- Notify browser users when the host has a new web build. Update when idle or choose Update now or Later; active editors and pending or uncertain writes prevent refresh. Restore the mail view and selected message afterward. Related to [#109](https://github.com/collection-of-things/emc2/issues/109).

### Fixed

- Keep inline conversation Forward actions bound to the selected message ([#124](https://github.com/collection-of-things/emc2/pull/124)).

- Keep browser update refresh paused when bulk mail actions report an unknown outcome.

- Keep formatted email tables readable and show supported embedded images in their original position after Show images, including recovery of older cached imports ([#133](https://github.com/collection-of-things/emc2/issues/133)).

- Keep midnight labels clear of the shaded outside-day notice in Calendar weeks that cross daylight-saving changes. [#130](https://github.com/collection-of-things/emc2/issues/130)
- Keep a newer composer open when delayed Forward preparation completes, and prevent duplicate Forward requests ([#51](https://github.com/collection-of-things/emc2/issues/51)).
- Keep draft dates clear of the Delete draft button and show the inbox's account labels and colour dots, including privacy-safe names when personal text is hidden. [#115](https://github.com/collection-of-things/emc2/issues/115)

### Documentation

- Give issue reports explicit scope, acceptance criteria and verification plans so contributors and agents can work from observable requirements. Separate planned checks from evidence, add missing bug-report environments and add privacy confirmations to feature requests.

- Make pull requests easier to scan with explicit problem and result fields, before/after evidence, rollback and affected scope. Keep verification, ownership and review in collapsed blocks, and document stack merging with verification and review for each layer. Related proposal: [#128](https://github.com/collection-of-things/emc2/pull/128)

## 0.2.16 - 2026-10-27

### Added

- Open Emc² on a phone through private Tailscale HTTPS. Pair with a one-use QR invitation, approve the matching code on the host, and unlock with a passkey. Revoke phone access from Settings. [#84](https://github.com/collection-of-things/emc2/pull/84)
- Add customizable two-key Gmail-style sequences and new shortcut defaults, including O to open, S to pin, B to snooze, A to reply all and G sequences for mail views. Retain single-key customization and existing saved bindings. [#112](https://github.com/collection-of-things/emc2/pull/112)
- Enable or disable mouse side-button history in Settings. Existing single-click and double-click opening preferences remain available. [#112](https://github.com/collection-of-things/emc2/pull/112)

### Changed

- Show account status before the full cached mailbox finishes loading. Mail counts remain unknown until the snapshot is complete, and a failed read offers Retry loading mail. [#108](https://github.com/collection-of-things/emc2/pull/108)
- Reduce repeated cached-mail copying and skip unnecessary database rewrites while preserving mail, attachments and drafts. [#107](https://github.com/collection-of-things/emc2/pull/107)
- Distinguish the receiving account from sorting status in All accounts, including compact rows. Hide redundant account labels when one account is selected and retain privacy-safe labels. [#104](https://github.com/collection-of-things/emc2/pull/104)
- Use a navigation drawer, compact Settings picker, larger touch controls and stacked reply context on narrow screens. Keep the saved side-by-side mail layout visible when no message is open. [#84](https://github.com/collection-of-things/emc2/pull/84)
- Refresh visible browser inbox state on return to the tab and every 15 seconds. [#84](https://github.com/collection-of-things/emc2/pull/84)

### Fixed

- Wait for a complete cached-mail snapshot before starting automatic browser sync, including after an initial read failure. [#108](https://github.com/collection-of-things/emc2/pull/108)
- Skip the empty reader when cycling keyboard focus with F6. [#84](https://github.com/collection-of-things/emc2/pull/84)

### Security

- Protect browser access with expiring sessions, host-approved phone pairing and origin/CSRF checks. Keep browser data separate from desktop profiles and protect browser encryption keys in the OS credential store without a weaker fallback. [#84](https://github.com/collection-of-things/emc2/pull/84)

### Documentation

- Require explanations when closing issues or pull requests, with links to merged fixes or ongoing work. [#113](https://github.com/collection-of-things/emc2/pull/113), [#114](https://github.com/collection-of-things/emc2/pull/114)
- Separate this release from legacy unversioned notes and require clear, source-linked changelog entries and matching published release notes for future releases.

## 0.1.5

- Ship the background tray, native new-mail notifications, shortcut bar, context menus, brand logos and UI refresh with Windows, macOS and Linux installers.
- Release every merged main push automatically as a patch version with published installers; minor and major releases stay manual.

## 0.1.4

- Show total GitHub installer downloads across Windows, macOS and Linux on the showcase website, with a ten-minute cache and the last successful count retained during GitHub outages.
- Rename the application to Emc². Installers are published as `Emc²-0.1.4-win-x64.exe`, `Emc²-0.1.4-mac-arm64.dmg`, `Emc²-0.1.4-mac-x64.dmg` and `Emc²-0.1.4-linux-x64.AppImage`.
- Carry an existing installation across the rename in one automatic step: the first launch under the new name moves `mail`, `settings.env` and `Local State` from the old app-data folder into the new one and marks the migration so it runs once. The old folder is left in place.
- Rename the local MCP server to `emc2`, so existing `claude mcp add --transport http` registrations must use the new name.
- Keep the Windows application id and the installer identity unchanged, so an installed copy is upgraded rather than installed alongside the old one.

## 0.1.3

- Add cross-platform CI and version-tag releases for Windows x64, macOS Apple silicon and Intel, and Linux x64 installers. Retain CI artifacts for one day and attach installer checksums to releases.
- Give each CI run and rerun a distinct application version and installer filename. Replace rebuilt platform artifacts on reruns. Keep tagged releases at the matching release version.
- Make HTTP and HTTPS URLs in email bodies clickable and keyboard accessible.
- Keep surrounding curly quotes outside email link destinations.
- Open HTTP links through the existing desktop browser handoff. Keep local API routes and unsupported protocols blocked.
- Keep message HTML escaped. In address privacy mode, mask URLs containing email addresses and omit their link targets.
- Record the inbox and Settings review in [repository knowledge](docs/KB.md).
- Document the synthetic browser checks and the untested native Windows handoff.
- Add project agent instructions and contributor guidelines with repository links, verification commands and mail privacy safeguards.
- Add unsigned macOS DMG and ZIP packaging with a macOS icon derived from the existing artwork. The Windows installer command is unchanged.
- Add native macOS menus and spacing for window controls. Keep the mail service running when a user cancels quitting with an unsent draft.
- Use platform-neutral encryption errors and document macOS app-data storage.
- Exclude local environment files, private keys, mail databases and session records from packages, and expand Git ignore rules.

## 0.1.2

- Existing Windows release with sender logos, address privacy controls and MCP settings.
