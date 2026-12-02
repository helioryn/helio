# Security and privacy design

This document is the design and threat model. [`SECURITY.md`](../SECURITY.md) is
the vulnerability-reporting policy; [`PRIVACY.md`](../PRIVACY.md) is the user-facing
data statement. Where this document says "planned", the capability does not exist
yet and must not be described as shipped.

## 1. Assets

1. **Note content and attachments** — the user's intellectual work, often
   sensitive (journals, client files, health or legal notes).
2. **File-system integrity** — the vault must not be modified outside the user's
   intent; other files on the machine are out of scope and must remain untouched.
3. **Credentials and keys** — sync keys, API keys, signing keys.
4. **Application integrity** — the binary and update channel.
5. **Usage privacy** — what the user reads, searches, and installs.

## 2. Trust boundaries and threat model

| Adversary | Capability assumed | In scope? |
|---|---|---|
| Malicious note content | Crafted Markdown, links, frontmatter, huge files | Yes |
| Malicious plugin | Arbitrary code inside the plugin sandbox; hostile manifest/CSS | Yes |
| Malicious sync peer / shared folder | Crafted bundle, paths, sizes, divergent state | Yes |
| Local unprivileged process | Reads files the OS permits; cannot attach to the app | Partly (OS-level, not app-level) |
| Network attacker | Intercepts traffic | Update checks/downloads only; no sync transport yet |
| Hosted relay operator | Reads stored data | Future; design must prevent it |
| Compromised dependency | Code execution at build or runtime | Mitigated, not eliminated |
| Physical attacker with unlocked device | Full user access | Out of scope (OS disk encryption) |
| Malicious update | Replaces the binary | Future; requires signing |

**Explicit non-goals today:** multi-user authorization, server-side access
control, protection against a compromised OS or a user with debugger access, and
plausible deniability.

## 3. Security architecture (implemented)

### File-system confinement

- Every note path is normalized and checked: no absolute paths, `..` traversal,
  Windows drive prefixes, hidden directories, or `.helio` internals.
- Writes create a unique temp file in a sibling directory, `fsync` where
  supported, then atomically rename over the target.
- The nearest existing ancestor is canonicalized before directories are created,
  and the parent is canonicalized after; a symlinked directory cannot redirect a
  write outside the Helio folder.
- `.helio`, `.helio/sync`, and `.helio/plugins` refuse to be symlinks and must
  resolve inside the Helio folder.
- Plugin reads use a checked read that resolves inside the Helio folder; plugin
  writes are limited to watched notes. `.helio`, hidden paths, and symlinks are
  refused and audited.
- Sync import sanitizes peer paths, skips hidden/escaping paths, caps bundles at
  128 MB, and skips symlinked notes.

### Plugin isolation

- **Declarative tier:** commands, templates, and CSS. No code execution. CSS is
  rejected if it contains `@import`, `url()`, scriptable constructs, or escape
  sequences, so a style grant cannot make network requests.
- **WASM tier:** a module with no WASI, a 64 MiB memory ceiling, and a fuel
  budget. All host calls check a capability on every invocation.
- Capabilities are per-Helio, explicit, revocable, and re-consented when a
  plugin update adds one. Every check and denial is written to an audit log.
- Plugin code never runs in the webview and cannot reach the DOM directly; UI
  surfaces are declarative.

### Webview

- A Content-Security-Policy restricts scripts, objects, frames, forms, and
  connections.
- The app makes one kind of background request: an update check against the
  signed release feed (and, on Android, the public GitHub releases API). The
  request contains the app version and OS/architecture, never notes, file names,
  search terms or an account. Automatic checks can be disabled; the desktop
  updater verifies a minisign signature before installing. There is no
  telemetry, analytics, account or remote font.
- Tauri IPC commands validate paths and return errors rather than panics.

### Supply chain

- `cargo audit` in CI on both lockfiles; 0 known vulnerabilities at baseline.
- `npm audit --omit=dev`; Dependabot with grouped weekly updates.
- Secret scanning and push protection on the public repository.
- Pinned Rust toolchain; committed lockfiles.
- CI is the only build path for releases (once release automation exists).

## 4. Plugin permission model

| Capability | Grants | Enforced by |
|---|---|---|
| `vault.read:<glob>` | Read matching watched notes | Checked read + glob match + audit |
| `vault.write:<glob>` | Write matching watched notes | Path check + grant + audit |
| `commands` | Register palette commands | Manifest validation |
| `ui.style` | Inject a stylesheet | CSS sanitizer + audit |
| `ui.panel` (planned) | Declarative panel | Not implemented |
| `net:<host>` (planned) | Outbound request to one host | Not implemented; no network host function exists |
| `background` (planned) | Run without user action | Not implemented |

A plugin is inert until granted. A grant is scoped to one Helio folder and stored
in `.helio/plugins/grants.json`; removing the Helio folder removes the grant.
There is no implicit "app access" and no ambient network.

**Known weakness:** the WASM host ABI is young and not independently reviewed.
Fuel and memory limits bound resource use, not correctness.

## 5. Data protection

| Data | At rest | In transit |
|---|---|---|
| Notes | Plain Markdown in the user's folder; OS permissions only | None today |
| Index | SQLite in `.helio/`, unencrypted, derived from notes | N/A |
| Sync state | Loro snapshots in `.helio/sync/`, unencrypted | Shared folder (iCloud/Dropbox/git) is whatever that provider does |
| Preferences | Local config, no secrets | N/A |
| Plugin grants/audit | Local JSON, no secrets | N/A |

**Statement we can defend:** Helio does not encrypt local files; it relies on the
operating system's disk encryption and file permissions. The index and sync state
are as sensitive as the notes. Users who need encryption at rest should use
FileVault/BitLocker/LUKS or an encrypted container.

**Statement we cannot make:** "end-to-end encrypted" — there is no relay and no
key management yet.

## 6. Encryption design (planned, not implemented)

Do not invent cryptography. The design constraint is that the relay must never
see plaintext.

- **Primitives:** X25519 for key agreement, XChaCha20-Poly1305 for authenticated
  encryption, HKDF-SHA256 for derivation, Ed25519 for device signatures — all via
  a reviewed library (RustCrypto or libsodium bindings), not hand-rolled.
- **Vault key:** random 256-bit key generated on first device. Per-device keypair;
  the vault key is wrapped to each device's public key. The relay stores wrapped
  keys and ciphertext only.
- **Enrollment:** new device shows a short authentication string; an existing
  device approves and wraps the vault key. No email-based recovery by default.
- **Recovery:** user-held recovery key (printed/offline), optional escrow the user
  explicitly enables. Losing all devices and the recovery key means losing sync
  access, not local files.
- **Revocation:** remove a device's wrapped key; rotate the vault key and re-wrap
  for remaining devices. Document that a revoked device may retain plaintext it
  already had.
- **Transport:** TLS plus application-layer encryption; authenticate the relay to
  the client, not just the client to the relay.
- **Metadata:** the relay necessarily sees account, device, vault IDs, sizes, and
  timing. Minimize and document; do not claim metadata privacy.
- **Verification:** external review and published test vectors before any claim.
  Until then, call it "encrypted sync (beta)" at most.

## 7. Privacy commitments

- No telemetry, analytics, crash reporting, or "anonymous usage" by default.
- No account required for local use.
- No content leaves the device unless the user configures a sync folder or
  explicitly invokes a future network feature.
- AI is opt-in and per-vault. Hosted models require an explicit key and a clear
  statement of what is sent. Local models are preferred.
- No sale or sharing of user data. No advertising.
- Deleting the app or `.helio/` does not delete notes; uninstalling does not
  phone home.
- Privacy policy changes are versioned in the repository.

## 8. Known limitations and residual risk

1. CSP permits `'unsafe-inline'` for scripts/styles. No untrusted HTML sink was
   found, but an injected script would execute.
2. No independent security audit or fuzzing. Parser and path handling are tested
   adversarially, not proven.
3. Local files and index are unencrypted; OS-level protection is assumed.
4. The sync transport trusts the shared folder's access control. A peer with
   write access can inject content that will be merged; path/size checks reduce
   blast radius but do not authenticate the peer.
5. WASM plugins are sandboxed by wasmtime but the host ABI and capability checks
   are project code, not formally verified.
6. Dependencies carry warning-level advisories inside wasmtime/Loro internals
   (`heapless`, `atomic-polyfill`) and Tauri's desktop stack (`glib`, `zbus`,
   `zvariant`, build-tooling `chrono`/`proc-macro-error`); none is a known
   vulnerability, and the upstream reachability was not proven either way.
   Re-check them when Tauri updates.
7. Android preview is signed with a local key and has no update channel.
8. No auto-update means no remote-code path, but also no fast security patch.
9. The threat model excludes a compromised OS, malicious local processes with
   the user's privileges, and physical access to an unlocked device.

## 9. Security review checklist for future changes

- Does the change add a path? Normalize, confine, and test symlinks/traversal.
- Does it add a plugin host call? Check a capability, audit it, bound resources.
- Does it add network I/O? Default off, explicit host allowlist, document data.
- Does it render user content? No `innerHTML` with untrusted input; sanitize.
- Does it touch sync? Test divergent state, deletion, rename, oversized bundles,
  and interrupted import.
- Does it add a dependency? Justify it, check licence, run `cargo audit`/`npm audit`.
- Does it change a security claim? Update this file and `SECURITY.md` in the same
  commit.
