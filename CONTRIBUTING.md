# Contributing to Emc²

For people and AI contributors. Project map, change rules and mail privacy
rules are in [AGENTS.md](AGENTS.md). Before starting, AI contributors must
read it and [SKILLS.md](SKILLS.md), then follow the procedures that match the
task. Report vulnerabilities privately via
[SECURITY.md](SECURITY.md), never in public issues.

## Coordinate before starting

1. The canonical GitHub repository is
   [collection-of-things/emc2](https://github.com/collection-of-things/emc2).
   Confirm metadata and remotes before writing; a fork's `origin` may differ.
   [git.cafe](https://git.cafe/collection-of-devs/aggregate-mail) has separate
   issue and PR identifiers. Resolve linked equivalents by URL and scope,
   never by matching numbers. If you cannot inspect the target, stop and
   report the gap.
2. Before creating an issue or PR, search open and closed upstream issues
   and PRs for the same problem or change. Read matching discussions and
   check ownership. Record matches or that none were found. If the search
   cannot be completed, stop creation and report the gap.
3. Reuse matching work with its owner's agreement. Do not create duplicates,
   reopen rejected work or repeat a completed fix.
4. Create a new issue only if none covers the task. A small isolated docs fix
   may use its PR as the record. Link an existing issue from a new PR, and
   confirm no existing PR covers the change.
5. In that one issue or PR, record scope, owned paths, base and feature branch,
   owner, linked PR, required checks and status.
6. Before editing, resuming or pushing, confirm the current owner. Get the
   owner's or a maintainer's agreement before overlapping or taking over.
   Record splits, pauses, transfers and releases. Silence or staleness never
   transfers ownership. If claims conflict, stop for a maintainer.
7. One task per feature branch and worktree, one delivery owner, one writer
   per branch. Helpers work on non-overlapping scopes and return evidence. A
   human owner is accountable for agent output.

Repository commit, PR and template procedures take precedence over generic
personal skill defaults. Explicit user instructions and safety rules still win.
Use private tools locally; shared contributions must remain portable and must
exclude private skills, configuration, machine paths and session context.

## Keep git.cafe task state current

Anyone using git.cafe must keep the issue's State current. Set In progress
when work starts and Done only after required checks and acceptance, including
merge when required. Update State when work pauses, resumes or is canceled.
Record blockers and confirm updates were saved. Report failed updates.

## Issues and labels

Use the matching [issue template](.github/ISSUE_TEMPLATE/) for the submission. Keep its sections and fill required fields. Mark fields
that do not apply; do not invent evidence. State the problem, expected result,
scope, observable acceptance criteria and planned verification so a contributor
or agent can act on the issue. Use Unknown for details that need investigation.
Keep planned checks separate from observed evidence; completed checks identify
the command or target, result and version or revision. Apply one type label:

| Label | Use for |
| --- | --- |
| `bug` | Broken behavior |
| `feature` | A new capability |
| `enhancement` | Improvement to existing behavior |
| `documentation` | Documentation-only changes |
| `chore` | CI, dependencies, releases, maintenance |

## Closing issues and pull requests

Anyone closing an issue or PR must comment with the reason. If it is linked
to another issue or PR, include that link and comment there with the reason
and a link back. If the fix already exists or is being implemented elsewhere,
link to the fixing commit or PR and state whether it is merged or still in
progress. Confirm the comments are posted before closing.

For a completed fix, first verify that the fixing PR merged, the merged content
covers the issue's acceptance criteria, and the required evidence is current.
Comment on the issue with the completion reason, fixing PR URL and remaining
proof limits. Comment on the fixing PR with a reciprocal issue link and reason.
Do this even if a closing keyword already closed the issue automatically.

Resolve any linked GitHub and git.cafe equivalents by their full URLs and
acceptance scope. Reconcile comments, closure and git.cafe State on both hosts;
do not assume automatic synchronization. Read back each saved comment and
state. If a counterpart cannot be resolved or a host is unavailable, report the
gap and leave that reconciliation pending. Stop before closing unfinished or
partially covered scope; describe remaining work in the existing task record.

## Set up

Rust 1.99.1 is the only desktop application toolchain and is pinned by
`rust-toolchain.toml`. The app does not use Node, npm, Electron or a browser
runtime. From the repository root:

```sh
rustup toolchain install 1.99.1 --profile minimal --component rustfmt --component clippy
cargo run -p emc2-app --locked
```

`rust-toolchain.toml` selects the pinned toolchain for subsequent Cargo
commands; setting a global rustup default is not required. Use synthetic
accounts and isolated profiles for development. `MAIL_DATA_KEY` and other
secrets are described in [docs/KB.md](docs/KB.md); never commit them. Bun is not an application runtime, but remains the runner
for `scripts/check-commit-emails.mjs` before pushing.

## Branches and commits

- Fetch canonical `main` before preparing the task branch. Branch from it as
  `<type>/<topic>`, using `feat`, `fix`, `docs`, `chore` or `test`.
- Imperative commit subjects; `feat:`, `fix:` or `test:` prefixes are common.
- Never start a subject with `Release `; it is reserved for manual version
  commits.
- Check author/committer metadata for private details before pushing.

## Verify

| Change | Run |
| --- | --- |
| Rust workspace (`crates/`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`) | `cargo fmt --all -- --check`, `cargo check --workspace --all-targets --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` and `cargo run -p emc2-app --locked -- --list-scenes` |
| Native Windows or macOS behavior | Startup on the affected OS and architecture, including the OS credential-store path |
| Android (`android/`) | Bounded unit tests, lint, APK build and synthetic Device Hub smoke per [docs/android.md](docs/android.md); desktop checks still apply to shared/root application changes |
| Website (`website/`) | The commands in [website/AGENTS.md](website/AGENTS.md); keep it independent from the Rust workspace |
| Documentation only | Relative links, command names, factual claims, `git diff --check` |

- `cargo test --workspace --locked` covers the Rust unit and integration tests,
  including storage, provider/mail-action and MCP behavior. Focused Cargo test
  filters may be used while diagnosing, but they do not replace the workspace
  result.
- `--list-scenes` is a headless debug-build smoke check that returns before
  window or GPU setup. It does not prove interactive rendering or platform
  credential-store behavior.
- There is no `scripts/documentation.py`; do not invent doc commands.
- Report live sign-in, mailbox changes, sending, interactive UI and
  installed-app acceptance separately from automated results.
- Follow the live-browser-testing restriction in PRODUCT.md.

### Bounded local verification

On shared Linux hosts, the following wrapper is required for tests and builds.
Set `FLEET_BIN` to the verified Fleet executable supplied by the host owner.
Do not silently install a runner or run without containment when it is missing.
Run one job at a time and limit parallel codegen:

```sh
test -x "$FLEET_BIN" || exit 125
"$FLEET_BIN" verification bounded --memory-mib 1024 --timeout 120 -- \
  cargo fmt --all -- --check
"$FLEET_BIN" verification bounded --memory-mib 4096 --timeout 1800 -- \
  env CARGO_BUILD_JOBS=2 cargo check --workspace --all-targets --locked
"$FLEET_BIN" verification bounded --memory-mib 4096 --timeout 1800 -- \
  env CARGO_BUILD_JOBS=2 cargo clippy --workspace --all-targets --locked -- -D warnings
"$FLEET_BIN" verification bounded --memory-mib 6144 --timeout 3600 -- \
  env CARGO_BUILD_JOBS=2 cargo test --workspace --locked
"$FLEET_BIN" verification bounded --memory-mib 6144 --timeout 1800 -- \
  env CARGO_BUILD_JOBS=2 cargo run -p emc2-app --locked -- --list-scenes
```

Adjust memory and jobs to the host without removing containment. Exit 125 means
containment or cleanup failed; stop and report it. After a failed test,
preserve its first log, diagnose the first failure and run only the affected
check after one bounded fix. Never rerun a runaway test unchanged. A new
session or worktree does not invalidate matching evidence.

Record command, exit status, source/input hashes and log path. Native checks
also need OS, architecture, artifact digest when applicable, deadline and
process cleanup. Fleet's Linux command is not a macOS or Windows runner; use
the platform's reviewed bounded lifecycle. Keep Cargo and Gradle commands
portable for the supported host matrix. The [journey map](docs/user-journeys.md)
identifies focused checks; the [installed smoke recipe](docs/installed-smoke.md)
defines acceptance beyond them.

## CI and releases

- [CI](.github/workflows/ci.yml) is the consolidated Rust workflow. It installs
  Rust 1.99.1 from `rust-toolchain.toml` on GitHub-hosted Ubuntu and runs
  `cargo fmt --all -- --check`, `cargo check --workspace --all-targets
  --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
  `cargo test --workspace --locked`, the headless `emc2 --list-scenes` smoke
  and `cargo audit`. It has no packaging, release or publishing
  authority.
- The legacy Electron `nightly.yml` and `release.yml` workflows were removed
  with the Electron/Node application stack. There is no automated installer or
  updater publication in the Rust-only tree; adding native packaging, signing,
  release automation or an updater is separate scope and needs explicit review.
- Repository protections and Actions enablement are separate settings. Deleting
  or replacing workflows does not remove required checks, merge-queue rules or
  approvals. A maintainer must reconcile any requirements for removed CI before
  merging; do not fabricate passing statuses or bypass protections. Direct
  pushes, force pushes and deleting `main` remain prohibited.
- Local verification in the table above and independent review remain required
  unless the task owner explicitly prohibits execution. Report such checks as
  unrun. Do not dispatch Actions as a substitute without authorization.
- Workflow changes normally use actionlint 1.7.12 locally. PR creation does not
  authorize hosted execution or publishing.
- Commits must use your GitHub noreply email. Enable GitHub's **Keep my email
  addresses private** and **Block command line pushes that expose my email**,
  then set `git config user.email <id>+<login>@users.noreply.github.com`.
  Before pushing, run `bun scripts/check-commit-emails.mjs origin/main..HEAD`.
  Commit privacy is no longer checked automatically by a PR workflow.
- Never commit generated output, local app data, keystores or credentials.

## Changelog and release notes

- Every user-visible change adds a short entry under `Unreleased` in
  [CHANGELOG.md](CHANGELOG.md). Explain the resulting behavior and user benefit;
  link the issue or PR. Do not use commit subjects as the whole explanation.
- Group entries under Added, Changed, Fixed, Security or Documentation as needed.
  Combine duplicate entries. Preserve meaningful limits and compatibility notes.
- Before a release, compare with the previous published tag. Move only new
  changes into a dated version section, newest first, and leave `Unreleased`
  available for the next change. Do not carry already-released changes forward.
- When a maintainer publishes a release, use that version section as the
  release body. The release owner reads the saved body back after publication,
  fixes it with `gh release edit <tag> --notes-file <file>` if needed, and
  verifies the text and links before reporting the release complete.
- Keep test receipts and internal implementation notes in the PR or relevant
  repository docs. They do not replace user-facing release notes.

## Pull requests

- Use [the PR template](.github/PULL_REQUEST_TEMPLATE.md). Keep its headings,
  collapsed blocks and checklist, fill the fields, and mark missing proof or
  fields that do not apply. Delete Stack
  for a single PR. Check only verified items.
- Explain the problem, resulting behavior and checks; include repro steps for
  bugs and before/after evidence. Add a diagram or sketch when helpful.
  Record each applicable command or target, platform, exit status or observed
  result, tested revision and remaining proof gaps in Verification. Keep
  ownership and review details in their collapsed blocks.
- State rollback steps, any lasting effects that a revert cannot undo, and
  who or what could be affected in Merge risk.
- Split related changes into a stack when they need separate PRs: one PR per
  change, each based on the branch below it and the bottom one on `main`.
  Each PR may contain multiple commits and must list every layer from bottom
  to top, marking the current PR. Name its immediate parent branch and PR,
  dependency issues and acceptance criteria, and bottom-first merge order.
  Record `none` for a standalone PR's parent and dependencies.
- Merge stacks from the bottom up. After a layer merges, rebase the remaining
  changes onto the updated target and retarget PRs as needed, preserving each
  layer's scope. Refresh affected verification and independent review for the
  current base, head and full diff before merging each layer. The merge gates
  below apply to every layer.
- Keep the diff in the agreed scope; use synthetic data in captures.
- Before pushing or filing, fetch the current target and rebase the task branch
  onto it. Before every merge, fetch and rebase again, even if the forge reports
  the branch mergeable. Resolve conflicts without dropping foreign work and
  push the updated branch before merging. After a parent merges, fetch its
  updated target and reconcile the remaining stack bottom first.
- All required checks must pass on the updated revision, including documented
  local checks when hosted CI is absent. Do not merge with failed, pending,
  missing or stale required results. If the target branch advances, update
  again and refresh affected verification and review. Bind receipts to the
  exact target/base SHA, head SHA, tree and complete diff identity, plus relevant
  source, dependency and configuration inputs, command, result and log location.
  Reuse a passing check only when its relevant inputs match; a new session alone
  does not invalidate it. A changed base, head or diff requires current review.
  Verify the combined stack with the complete Rust workspace checks;
  isolated layer checks alone do not prove the integration.
- Before merge, a reviewer other than the author reviews the current base,
  head and full diff. Required approvals must be current and blocking feedback
  resolved. Assignment is not approval or merge authority.
