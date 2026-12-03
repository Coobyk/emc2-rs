# ADR 0151: Rust-only native client

Date: 2026-12-03

## Status

Accepted

## Context

Emc² had two desktop implementations in the repository: the original Electron,
React, TypeScript, Vite and bundled Express/Node mail service, and a native Rust
workspace using Rune. Maintaining both stacks split verification, packaging,
security review and product work across incompatible renderers, runtimes and CI
lanes. The native workspace now contains the domain model, encrypted storage,
provider access, MCP boundary and desktop shell needed to continue development:

- `crates/emc2-core`: mail and workspace domain types, content sanitization,
  search, sorting, privacy and inbox rules.
- `crates/emc2-store`: wire-compatible AES-256-GCM encrypted SQLite storage,
  OS-credential key protection, backups, legacy migration planning and storage
  maintenance.
- `crates/emc2-mail`: provider transports, mail actions, MIME handling, remote
  image and unsubscribe guards, AI sorting, agent proposals and loopback MCP.
- `crates/emc2-app`: the native Rune desktop shell and `emc2` binary.

The Electron implementation still had important historical behavior encoded in
React components, Express routes, Node tests and desktop-main process code.
Those implementation contracts were ported selectively into the Rust crates;
they are no longer maintained as a parallel product. Electron packaging and
updater infrastructure also continued to impose release obligations even though
no Rust installer or updater path exists yet.

## Decision

Remove the Electron, Node.js, React, Express, Vite and TypeScript desktop
implementation completely. Emc² desktop development is standardized on the
Rust/Rune workspace rooted at `Cargo.toml` and pinned by
`rust-toolchain.toml` to Rust 1.99.1. The standalone `android/` client and the
independent `website/` project remain outside that desktop workspace.

The removed implementation includes the `desktop/`, `src/`, `server/`,
`shared/`, `public/` and `build/` source trees, Node package manifests and
TypeScript/Vite entry points, Electron-specific scripts, and Electron release,
nightly and Node CI workflows. Application icons are owned by
`crates/emc2-app/assets/`. `.github/workflows/ci.yml` is the consolidated Rust
CI workflow; there is no supported Electron build, browser target, Node CLI,
systemd web deployment or automated Rust installer/updater release path.

Legacy user data is not abandoned. `emc2-store` retains pure-Rust support for
the pre-rename profile move, read-only inspection and planning for copied
Electron profiles, documented safeStorage ciphertext formats, OS-specific key
inputs and fail-closed storage invariants. That support must never rewrite or
weaken an existing protected Electron profile. Presence of migration code is
not a claim that every legacy profile can be imported without its original
OS-bound secret.

## Superseded records

The following Electron-era operational decisions are superseded as active
implementation or release guidance. They remain historical records and must not
be rewritten:

- Packaging, signing, installation and updater operation: ADR 0001, ADR 0003,
  ADR 0010, ADR 0011, ADR 0016, ADR 0019, ADR 0039, ADR 0041,
  ADR 0042 (`0042-macos-source-updates`), ADR 0078, ADR 0080
  (`0080-macos-automatic-replacement`), ADR 0094, ADR 0103 and ADR 0142.
- Electron/Node CI and release automation: ADR 0002, ADR 0004, ADR 0055 and
  ADR 0058 through ADR 0065, ADR 0105 and ADR 0116.
- Browser, phone-browser and web-deployment targets: ADR 0080
  (`0080-local-browser-access-gate`), ADR 0081, ADR 0082, ADR 0085, ADR 0096,
  ADR 0097, ADR 0104 and ADR 0112.
- Node CLI hosting and packaging: the CLI-specific portions of ADR 0070
  (`0070-cli-mcp-capability-contract`), ADR 0108 and ADR 0115. MCP itself is
  not removed; its active implementation is the Rust loopback server in
  `crates/emc2-mail`.

Renderer and shell ADRs written against React/Electron are superseded only as
implementation guidance for that removed stack. Their product semantics remain
useful history, and some have been ported to Rune, but citations to React
components, browser DOM behavior, Electron window chrome, renderer navigation
or Vite asset delivery no longer describe active code. This includes the
implementation-specific portions of ADR 0013, ADR 0014, ADR 0020, ADR 0022,
ADR 0023, ADR 0025, ADR 0026, ADR 0031 through ADR 0036, ADR 0043
(`0043-theme-matched-row-actions`), ADR 0048 through ADR 0052, ADR 0066 through
ADR 0069, ADR 0071, ADR 0073 through ADR 0075, ADR 0077
(`0077-floating-settings`), ADR 0086 (`0086-gmail-shortcuts-and-customization`),
ADR 0087, ADR 0090, ADR 0109, ADR 0111, ADR 0113, ADR 0114, ADR 0117, ADR
0119, ADR 0120, ADR 0124, ADR 0125, ADR 0127
(`0127-default-images-and-flush-mail-list`), ADR 0130, ADR 0131, ADR 0135
through ADR 0137, ADR 0139 through ADR 0141, ADR 0143 through ADR 0148 and
ADR 0150.

Storage, privacy, mail-safety, account and workflow decisions are not
blanket-revoked. Where the Rust crates implement the same behavior, the
existing accepted ADR remains important context; where the Rust implementation
is incomplete, current gaps must be documented rather than hidden by citing
Electron-era proof.

## Consequences

- Rust formatting, checking, linting, tests and the headless scene smoke are
  the active desktop verification lane. Node package commands, `tsx` tests,
  Electron startup checks and installer manifest validation are no longer
  applicable.
- There is no supported automatic desktop updater or published native
  installer until a separately scoped Rust packaging/release decision is made.
  Update code must not be represented as existing merely because Electron
  update ADRs remain in history.
- Documentation and tests must cite real Rust modules or test targets. Old
  `src/*.test.tsx`, `server/*.test.ts` and `desktop/*.test.ts` paths are not
  evidence.
- The OS key boundary remains fail-closed. The native client may use the OS
  credential store and the narrow Linux local-key fallback already recorded in
  ADR 0027, but must not replace or bypass an existing protected key.
- Electron profile migration work must preserve original artifacts and require
  the external master secret when the ciphertext format requires it. Copying a
  profile is not proof that its protected contents can be read.
- Feature parity is assessed per Rust implementation. Historical Electron
  behavior can guide ports, but unimplemented controls must be exposed as gaps
  rather than fake editable UI.
