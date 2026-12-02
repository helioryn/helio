# Security policy

Helio is pre-1.0 alpha software. This page describes what is supported, how to
report a problem, and the threat model the code is built against.

## Supported versions

The `main` branch and the latest alpha build. There is no long-term support
before 1.0.

## Reporting a vulnerability

Use **GitHub private vulnerability reporting**: open the repository's **Security**
tab and choose **Report a vulnerability**. Do not open a public issue for an
exploitable problem.

Please include:

- the commit or version,
- reproduction steps,
- the impact you believe it has,
- any suggested fix.

We aim to acknowledge within 72 hours and to ship a fix or mitigation within 90
days. Credit is offered unless you prefer otherwise.

## Threat model

- **Notes are plain files.** Anyone or anything with access to the vault folder
  can read them. Helio does not add encryption at rest to the Markdown; the
  disk's encryption is the boundary.
- **No server, no account, no telemetry** in this repository.
- **Plugins are untrusted.**
  - Declarative plugins run no code. They can create notes only inside the
    `vault.write` globs you grant.
  - WASM plugins run in wasmtime with **no WASI**: no filesystem, socket or clock
    imports. They see three host functions (`log`, `read_note`, `write_note`),
    each checked against the granted capabilities on every call. A fresh store
    per invocation is capped at 64 MiB of memory and 30 million fuel units.
  - Grants are per Helio folder. A plugin update that adds a capability requires
    re-consent. Capability checks and denials are appended to
    `.helio/plugins/audit.log`.
  - Reads and writes are limited to watched notes inside the vault. `..`,
    hidden/internal directories (including `.helio`) and symlinked paths are
    refused and audited. Stylesheets may not load remote resources (`@import`,
    `url()`) or scriptable CSS.
- **The webview runs under a Content-Security-Policy** that blocks remote
  scripts, objects, frames and form posts, and limits connections to IPC, the
  local dev server, and the GitHub releases API used by the Android update
  check. Inline style is permitted for CodeMirror and granted plugin styles;
  inline script is permitted for the theme bootstrap. There is no untrusted HTML
  sink: note text is rendered as text and search snippets are escaped.
- **Updates are signed on desktop.** The Tauri updater checks a minisign
  signature against the public key compiled into the app before installing.
  Android APKs are opened in the system browser and require the user's install
  confirmation; Helio cannot silently replace its own APK. Update checks send
  only app version and OS/architecture, never vault content.
- **Sync state is local.** The shared-folder transport writes JSON snapshots of
  CRDT state; it is **not end-to-end encrypted**. Anyone with access to that
  folder can read it. E2EE is planned for the hosted relay, not claimed for the
  folder transport.

## Dependency advisories

`cargo audit` reports **no known vulnerabilities** in either lockfile. It does
report warning-level advisories for `heapless` (0.7 via wasmtime's Cranelift /
postcard, 0.8 via Loro) and the unmaintained `atomic-polyfill`; those are
upstream internals, not code we call directly, and were not assessed as reachable
through Helio's use of those libraries. The desktop lockfile also reports
`chrono` and `proc-macro-error` through Tauri build tooling, `zbus_names` /
`zvariant` through the Linux opener/portal stack, and an unsoundness warning in
`glib` 0.18.5 (Tauri's GTK dependency). These are platform/runtime dependencies
we do not call directly; the Linux warning is the one to re-check when Tauri
updates its GTK stack. `chrono` was removed from `helio-core` (replaced by
`jiff`). CI runs the audit on every push.

## Known limitations

- Builds are not signed or notarized yet. Build from source for now.
- No third-party audit or fuzzing yet.
- `.helio/` is trusted local state. Do not open a Helio folder from an untrusted
  source without reviewing `.helio/plugins` and `.helio/sync`.
- The 64 MiB / 30M fuel limits are per WASM invocation, not a whole-app quota.

## Out of scope

- Attacks that require an already-compromised local account or disk access.
- Vulnerabilities in third-party dependencies that have no exploit path in
  Helio; report them upstream as well.
- Social engineering.
