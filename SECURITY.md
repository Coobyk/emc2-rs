# Security policy

## Supported versions

Security fixes land on `main` and ship in the next tagged release.

| Version | Supported |
| --- | --- |
| 0.1.3 and later | Yes |
| Earlier | No |

## Report a vulnerability

Report privately through GitHub's [private vulnerability
reporting](https://github.com/collection-of-things/emc2/security/advisories/new)
(Security → Advisories → Report a vulnerability). Include the version, the
platform, and the steps or proof of concept that show the problem.

Do not open a public issue for a vulnerability, and do not include mail content,
addresses, account names or credentials in a report. A reproduction against a
throwaway profile is easier to act on than one against real mail.

This is a volunteer project with no bug bounty. Expect an acknowledgement within
a few days and either a fix or an explanation of the risk in the next release.

## In scope

- The native Rust desktop application: interface, backend bridge, mail parsing,
  provider synchronization and sending in `crates/emc2-core`,
  `crates/emc2-store`, `crates/emc2-mail` and `crates/emc2-app`.
- The loopback MCP endpoint, including bearer authentication, agent grants,
  account/tool scoping and sending controls.
- Credential and storage handling: OAuth tokens, `MAIL_DATA_KEY`, OS-keyring
  entries, `key.protected`, the limited Linux `key.local` fallback, migrated
  `settings.env` content and the encrypted mail store.
- Legacy profile migration and read-only Electron-profile import planning in
  `crates/emc2-store/`.
- Rust dependency, build and CI configuration whose compromise could change the
  application users run.

## Out of scope

- Mail providers' own services and the mail servers they run.
- Problems that require an attacker to already hold administrator rights on the
  machine, or to hold the key that decrypts the local mail store.
- Missing hardening with no path to exploit, and reports from automated scanners
  with no reproduction.
- The historical Electron implementation and release artifacts, except for the
  current tree's read-only legacy migration/import behavior.

## Threat model

This section describes how the project weighs security reports and scan
findings. It supplements the scope above and does not widen it.

### Trust boundaries

1. **Mail content → parser and interface.** Bodies, headers, sender formatting,
   images and links are attacker-controlled. Formatted content is parsed only
   through the bounded allowlist in `crates/emc2-core/src/content.rs` and
   rendered by the native reader in `crates/emc2-app/`; sender HTML, scripts,
   stylesheets, fonts and active elements are not executed. Remote-image
   loading is bounded, consent-aware and privacy-aware in
   `crates/emc2-mail/src/remote_image.rs`.
2. **Provider responses → sync and send logic.** Gmail, IMAP and SMTP responses
   are untrusted input even though providers are selected by the user. Sync and
   send operations must retain message-size, depth, part and timeout limits and
   must not turn provider data into local authority.
3. **Local AI clients → MCP endpoint.** The axum MCP server binds only to
   loopback and is off by default. Bearer authentication is timing-safe, agent
   grants are account- and tool-scoped, and sending needs its own opt-in. Read
   and archive tools change mailbox state even with sending off. Agent replies
   open as drafts ([ADR 0053](docs/adr/0053-agent-replies-open-as-drafts.md)).
4. **Interface/backend → encrypted store.** UI actions cross into storage and
   network work only through typed backend operations in `crates/emc2-app` and
   `crates/emc2-mail`. `crates/emc2-store` owns encrypted SQLite persistence,
   transactions, recovery and key handling.
5. **OS credential store/profile → data key.** `key.protected` is unwrapped only
   through the OS-keyring boundary in `crates/emc2-store`. Existing protected
   profiles are never replaced or weakened. The Linux `key.local` fallback is
   limited to fresh or already-fallback Linux profiles and remains lower
   assurance ([ADR 0027](docs/adr/0027-linux-local-key-fallback.md)).
6. **Legacy Electron profile → migration/import.** Migration and import code in
   `crates/emc2-store` treats copied artifacts as untrusted input. It never
   rewrites legacy OS credential artifacts or bypasses a required original
   master secret.
7. **App → third parties.** Logo and favicon lookups use sender domains. AI
   sorting and agent providers receive mail content when the user configures
   them.

### Components

| Component | Code |
| --- | --- |
| Native interface | `crates/emc2-app/` |
| Mail model, content parsing, search, rules and privacy | `crates/emc2-core/`, especially `crates/emc2-core/src/content.rs` |
| Encrypted storage, keyring, migration and legacy import | `crates/emc2-store/` |
| Providers, sync, send, remote images, assistants and MCP | `crates/emc2-mail/` |
| Native application assets | `crates/emc2-app/assets/` |
| Build and dependency definitions | `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, crate manifests |
| Satellite clients | `android/`, `website/` |
| Repository automation | `scripts/`, `.github/workflows/` |

### Attackers

All of these matter:

- A malicious email sender.
- A malicious or compromised mail provider endpoint returning crafted protocol data.
- An unprivileged local process reaching the loopback MCP endpoint.
- Prompt injection through mail that reaches MCP clients or the AI features.
- A compromised dependency, build input or future distribution channel.
- Another non-administrator user on the same machine.

### Assets

These assets weigh equally:

- Account credentials and OAuth tokens.
- Mail content and personal data.
- The ability to send mail or change mailbox state as the user.
- `MAIL_DATA_KEY`, MCP bearer/agent tokens and OS credential-store secrets.
- Migrated `settings.env` content.
- `key.protected` and the limited Linux `key.local` fallback.
- The integrity of the installed app and its dependencies.

### Lower priority

These areas are ranked lower:

- The experimental Android client (`android/`).
- The project website (`website/`).
- Developer scripts and CI workflows (`scripts/`, `.github/`).
- The Linux `key.local` fallback ([ADR 0027](docs/adr/0027-linux-local-key-fallback.md)).
