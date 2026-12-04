<p align="center">
  <a href="https://emc2.collection-of-devs.workers.dev/">
    <img src=".github/assets/emc2-cover.jpg" alt="Emc² logo on the pink and purple brand artwork" width="960" />
  </a>
</p>

# Emc²

One inbox for every account, on Windows, macOS and Linux.

Emc² brings Gmail, iCloud, Fastmail, Yahoo and other IMAP accounts into one
native desktop email client. Read, search and reply across accounts without
switching between mail apps. The desktop app is written in Rust with the
Rune/wgpu interface toolkit; it does not use Electron, Node or a browser
runtime.

[Visit the website](https://emc2.collection-of-devs.workers.dev/)
· [Read the changelog](CHANGELOG.md)
· [Contribute](CONTRIBUTING.md)

## What you can do

- Read all your accounts in one inbox, with category tabs and account filters.
- Search cached mail and drafts, then save searches you use often.
- Archive, pin, snooze and select messages with the keyboard or mouse.
- Write replies with templates and signatures, use Undo send, or schedule a send.
- Import contacts, review unsubscribe destinations and keep local calendar events.
- Add AI sorting or connect an AI client through scoped MCP permissions and [reviewed proposals](docs/ai-and-agents.md#proposal-and-review-contract) when you choose.

## Get started

The current desktop implementation is the Rust workspace in `crates/`. Rust
1.99.1 is pinned by `rust-toolchain.toml`.

```sh
rustup toolchain install 1.99.1 --profile minimal --component rustfmt --component clippy
cargo run -p emc2-app --locked
```

Open Emc² and [connect an account](docs/accounts.md#connect-an-account). The
connection flow guides you through Google sign-in or an app password. Read and
sort your mail with local sorting, or use Teach to make rules for a sender or
group of messages.

Use synthetic accounts and isolated profiles for development. Do not test with
another person's saved mailbox or credentials.

## Your mail and optional AI

Emc² stores cached mail and account credentials in an encrypted database on
your computer. It connects to your mail providers to sync and send messages.
Snoozes and saved views stay local to this client.

AI sorting is optional. When you enable it, the app sends the sender, subject
and a short message preview to your configured AI provider. MCP access is off
by default and requires explicit account and tool permissions. An approved
`reply_to_email` request saves a local draft; only your own Send action in the
composer delivers it. See [local storage](docs/storage-and-backups.md#native-profile-storage),
[AI sorting](docs/ai-and-agents.md#local-and-jev-compatible-sorting) and
[MCP](docs/ai-and-agents.md#mcp-boundary) for the details.

## Native packaging status

The legacy Electron implementation, its Node service and its installer/update
workflows have been removed. This tree currently documents source builds of the
Rust-native client. A manual release workflow can build unsigned per-platform
archives with `SHA256SUMS.txt`, and Settings → About can check GitHub releases
manually; installers, signing, notarization and automatic update distribution
remain separate release scope and are not recreated by the build commands
above.

<!-- Keep existing README section anchors working after guide reorganizations. -->
<a id="contents"></a>
<a id="windows"></a>
<a id="macos"></a>
<a id="linux"></a>
<a id="local-browser-access"></a>
<a id="phone-access-over-tailscale"></a>
<a id="search-and-compose-tools"></a>
<a id="contacts"></a>
<a id="review-unsubscribe-requests"></a>
<a id="connect-an-account"></a>
<a id="advanced-google-oauth-setup"></a>
<a id="jev-sorting"></a>
<a id="other-providers"></a>
<a id="sync-recovery"></a>
<a id="inbox"></a>
<a id="mcp"></a>
<a id="keyboard-and-mouse"></a>
<a id="local-storage"></a>
<a id="development"></a>
<a id="ci"></a>
<a id="contributing"></a>
<a id="releasing"></a>
<a id="verification"></a>
<a id="command-line"></a>
<a id="encrypted-workspace-backups"></a>

## Guides

Pick the guide for what you want to do.

| Guide | What it covers |
| --- | --- |
| [Accounts](docs/accounts.md) | Google sign-in, app passwords, custom IMAP and sync recovery. |
| [Using your inbox](docs/mail-guide.md) | Search, saved views, compose, contacts, unsubscribe review and shortcuts. |
| [AI sorting and agents](docs/ai-and-agents.md) | Optional Jev sorting, MCP permissions and draft review. |
| [Storage and backups](docs/storage-and-backups.md) | Encryption, local data, backup contents and restore limits. |
| [Development](docs/development.md) | Source commands, workspace layout and verification. |

## Build and contribute

Start with [Contributing](CONTRIBUTING.md) for setup and required checks.
The Rust workspace uses `cargo run -p emc2-app --locked` for the desktop app;
no Node or Electron installation is needed. See [releases](CONTRIBUTING.md#ci-and-releases)
for publishing rules and [the changelog](CHANGELOG.md) for changes.

Report problems through [Issues](https://github.com/collection-of-things/emc2/issues).
Use [the security policy](SECURITY.md) for vulnerabilities.

## License

Emc² is available under the [MIT license](LICENSE).
