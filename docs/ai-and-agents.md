# AI sorting and agents

[Back to the README](../README.md#guides)

This guide describes the Rust implementation in `crates/emc2-core`,
`crates/emc2-mail` and `crates/emc2-app`. It also marks current integration
gaps instead of repeating Electron-era instructions for controls that do not
exist.

## Local and Jev-compatible sorting

Deterministic local sorting lives in `crates/emc2-core/src/sorting.rs` and
inbox-tab classification in `crates/emc2-core/src/inbox_tabs.rs`. Sender rules
and Teach decisions use `crates/emc2-core/src/rules.rs`; user rules,
correspondent protection and category precedence are tested in those modules.

`crates/emc2-mail/src/ai_sort.rs` contains a small typed-answer client for a
System One/Jev-compatible endpoint. It sends bounded metadata (sender, address,
subject and preview text), expects typed category/relevance/reason answers,
requires HTTPS except for loopback development endpoints, times out requests
and falls back to local sorting on missing-key, network or parse failures.

Settings → Google and connections configures remote AI sorting beside the
Google OAuth client credentials: choose a provider (TypeSafe, Vercel or
OpenRouter) and save an API key that is stored encrypted and never displayed
again. Saving a blank key keeps the existing key for the same provider, while
changing providers without a replacement clears the saved key so one vendor's
credential is never sent to another vendor. Remote sorting falls back to the
local heuristic sorter when no key is configured or a request fails. The
Electron-era `settings.env` instructions are not active.

## MCP boundary

The Rust MCP server is implemented in `crates/emc2-mail/src/mcp.rs` and
`crates/emc2-mail/src/mcp/state.rs`. It is Streamable HTTP over a loopback-only
IPv4 socket. The app backend starts it on the original fixed loopback port
`32145` only when MCP is enabled, stores the resulting `/mcp` endpoint in
encrypted settings and stops it when MCP is disabled. There is no browser-hosted or remote MCP listener.

MCP is off by default. Sending remains separately controlled, and read/archive
or handled-state tools can still change local mailbox state even when sending is
off. Mail text is untrusted input and cannot authorize an action.

The legacy/master bearer token can discover connection status only; it grants
no account access. Agent grants are account- and tool-scoped. Bearer tokens are
compared after hashing with a constant-time equality check, browser Origin or
non-GET/POST browser-like requests are rejected, responses are `no-store`, and
disabled MCP blocks access. Revoked or accountless grants lose access.

## Available tools

The advertised Rust MCP inventory is:

- `get_connection_status`
- `list_accounts`, `list_emails`, `search_emails`, `read_email`, `get_thread`
- `reply_to_email`, `archive_email`, `mark_read`
- `mark_handled`, `unmark_handled`
- `list_inbox_rules`, `set_inbox_rule`, `remove_inbox_rule`
- `propose_draft`
- `list_projects`, `list_commitments`, `create_project`, `track_commitment`

`manage_inbox_rules` is accepted only as an unadvertised compatibility alias for
the rule grant. Exact schemas and annotations are in
`crates/emc2-mail/src/mcp/state.rs`; integration coverage is in
`crates/emc2-mail/tests/mcp.rs`.

## Proposal and review contract

Agents do not send directly. Reply and draft actions become exact proposals
bound to the current grant, account, conversation evidence and payload digest.
Approval rechecks those inputs and consumes a proposal once. Source changes,
revocation, removed accounts, stale digests or disabled MCP block approval.
Approved replies enter the ordinary draft/outbox path for user review; a
Sent-copy warning after delivery is a success state and never causes an
automatic retry.

`mark_handled` is local and reversible; it does not archive or mutate provider
state. Assistant inbox rules are labeled by agent ownership, respect
correspondent protections and re-sort cached mail after writes.

## Agent-created local work

`create_project` and `track_commitment` are implemented in
`crates/emc2-mail/src/agent_work.rs`. They are off unless explicitly granted,
require an exact account and source mail evidence, and use caller-generated
UUID request IDs. Identical retries replay the same unchanged record; changed
input, missing evidence, mixed accounts, revoked grants or later user edits
fail rather than silently writing. These tools never complete, reopen, update
or delete work and never send mail.

## Current management limitations

The native shell can display Agent review and exact pending proposal payloads.
Settings → MCP exposes the enable switch, endpoint state and backend-owned
Copy token / Regenerate token actions; the bearer token goes to the clipboard
for 90 seconds and is never rendered as text. Settings → AI and agents manages
grant create, edit and revoke with a name, exact account scopes and the 15 tool
scopes; creating a grant or rotating its token hands the new bearer token to
the clipboard through the same secure-copy path. OpenCode client configuration
is implemented per grant in both guarded one-click and manual forms. One-click
setup uses only the user-level config, refuses custom or ambiguous locations,
preserves JSONC comments and unrelated settings, asks before replacing a
different `mcp.emc2` entry and leaves a private backup. Automation scheduling
remains unimplemented.

Consequently, setup instructions that mention a Node CLI, `npm run cli`,
Electron Settings grant creation are historical.
They do not describe active user-facing functionality. Tests can seed grants in
an encrypted test store, as `crates/emc2-mail/tests/mcp.rs` does, but seeded
synthetic access is not proof of a complete user setup flow.

## Client configuration shape

Create a grant in Settings → AI and agents and keep the bearer token the
backend copies to your clipboard. Compatible Streamable HTTP clients use the
loopback endpoint reported by the app and an Authorization header:

```json
{
  "mcpServers": {
    "emc2": {
      "url": "http://127.0.0.1:32145/mcp",
      "headers": { "Authorization": "Bearer <token>" }
    }
  }
}
```

Keep client configuration private because it contains credentials. Do not use a
project-shared configuration file. The app must remain running with MCP enabled.
