# Native candidate smoke recipe

This recipe records what an exact Rust `emc2` binary actually does. It is not a
release command. Use [the journey map](user-journeys.md) for expected states and
failure branches, and [bounded verification](../CONTRIBUTING.md#bounded-local-verification)
for commands on shared Linux hosts. Never run against saved accounts without
explicit scope.

There is no packaged installer or updater for the Rust client yet. "Installed"
here means the exact compiled binary under evaluation, copied or staged in the
location from which it will run. A successful Cargo build is not installed
acceptance.

## Identify and isolate

1. Coordinate the native slot with other owners. Confirm no competing build,
   startup check or live verifier. Quit an existing app normally only with
   authority; do not kill unrelated processes.
2. Freeze the source revision, `Cargo.lock` hash, Rust version, target OS and
   architecture. Record the candidate binary SHA256 before startup. Reuse only
   evidence whose source, inputs and artifact digest match exactly.
3. Create a private temporary profile owned by the test account. Never copy a
   saved profile, expose keys, bypass the OS credential store or suppress the
   Linux fallback warning.
4. Keep synthetic, installed and real-account evidence separate. Provider
   sign-in, mailbox mutation and sending need separate authority.

## Build and identify the candidate

From the tested revision:

```sh
cargo build --release -p emc2-app --locked
sha256sum target/release/emc2 2>/dev/null || shasum -a 256 target/release/emc2
```

On Windows, hash `target/release/emc2.exe` with an equivalent SHA256 tool.
Record the exact path used for subsequent checks. If the binary changes, start
over with a new candidate identity.

## Headless scene smoke

Run the scene listing against the exact candidate when invoking it directly,
or through Cargo for a build-tree smoke:

```sh
target/release/emc2 --list-scenes
cargo run -p emc2-app --locked -- --list-scenes
```

Require exit status 0 and the registered scene names, including `inbox`,
`reader`, `compose`, `today`, `calendar`, `settings`, `command-palette`,
`privacy` and `light`. This check must return before window or GPU setup. It
proves scene registration and binary startup only; it does not prove rendering,
profile access, provider sync, MCP or delivery.

## Isolated profile startup

Use a graphical desktop session on the target OS. Create an empty private
profile and start the candidate against it:

```sh
smoke_dir=$(mktemp -d)
chmod 700 "$smoke_dir"
target/release/emc2 --profile "$smoke_dir/profile"
```

Required observations:

- the process starts without a profile-open error;
- the main Emc² window appears as the native Rune application, not a browser or
  Electron window;
- no synthetic demo banner/state is required for the isolated profile;
- on a Linux host without OS-backed encryption, the persistent local-key
  warning is visible rather than hidden;
- no real account is connected and no provider traffic is required;
- the app quits normally through its window or application control.

After normal quit, require process exit and cleanup of owned helper threads or
processes. Inspect only this test's sanitized log and profile shape. Do not
print key material. The profile should contain `mail.sqlite` and the expected
key artifact for the platform; SQLite WAL sidecars can exist while or after the
store is used.

For controlled storage tests, `MAIL_DATA_KEY` may supply a canonical base64
32-byte key to a disposable profile. That path is a test override and does not
prove OS-credential protection. Never record or reuse the key.

## Interface sequence on that binary

Use the same candidate, isolated profile and OS user. Drive the native UI with
an authorized platform driver or record owner-observed results. If neither is
available, leave installed UI UNRUN. Do not substitute web-preview or historical
Electron evidence.

At minimum, verify these states at desktop and narrow widths, in light and dark
appearance where the OS permits:

| ID | Actions | Required observation |
| --- | --- | --- |
| navigation | Inbox → reader → Back/Forward → Today → Settings | Correct route each time; Settings is modal over the return route; focus and keyboard navigation remain usable |
| privacy | Toggle privacy and remote images with synthetic/demo content only | Personal text is redacted; images start hidden in privacy mode; reveal is session-scoped |
| compose | Open compose, enter synthetic recipient/subject/body, close as a draft, reopen from Drafts | Exact local draft survives; nothing is sent |
| schedule | Use Send later with a synthetic draft, inspect Scheduled, then cancel/edit | One authoritative outbox entry; cancellation restores the exact draft; no automatic resend |
| rules | Teach a synthetic sender rule and reopen Settings → Sorting | Rule is stored once, affects matching mail and is redacted appropriately in privacy mode |
| workspace | Create or inspect synthetic commitments/projects/calendar rows | Today, Projects and Calendar agree on local state without provider writes |
| mcp | Enable MCP only in the isolated profile, inspect endpoint, then disable it | Loopback endpoint appears only while enabled; disabling blocks later access |

## Receipt and stop conditions

For each check, record `{ layer, status, artifactSha256, evidence, gap }`, where
`layer` is synthetic, installed or real-account. Record timestamp, OS/arch,
Rust version, source revision and lockfile hash once. Never include tokens,
account IDs, key material or mail contents.

Stop on key destruction, unexpected access to a saved profile, mailbox mutation,
an unexpected send attempt, or a process that cannot be cleaned up. After one
diagnosed fix, rerun only affected checks on the corrected candidate. Do not
claim installed acceptance until startup, the relevant UI journey and normal
exit all pass on the exact same binary.
