# Release readiness

Baseline: `9210146` · Audit date: 2026-11-30 · Target: desktop 1.0, with an
Android preview as a separate, clearly labelled artefact.

Status legend: **Ready** · **Partial** · **Missing** · **Blocked**

## 1. Desktop readiness

| Area | Status | Evidence | Gap |
|---|---|---|---|
| Core scan/parse/index/search | Ready | 76 tests; 50k gate passes | No fuzzing; 100k notes untested |
| Editor | Partial | CodeMirror 6, live preview, autosave, wiki links | No tabs/splits, table editing, attachment preview, block refs |
| File management | Partial | Create note/folder | No rename, move, delete, drag-drop |
| Search | Partial | FTS5 BM25, snippets, tags, prefix/phrase | No scoping, history, saved searches, boolean UI |
| Graph/backlinks | Ready | Local + Helio folder graph, ghosts, backlinks | No filters, clustering, or graph performance gate |
| Properties/frontmatter | Partial | Parsed and indexed; raw YAML editable | No properties UI or validation |
| Settings | Ready | Theme, font, measure, autosave, index rebuild, About | No sync/account settings beyond folder |
| Plugins | Partial | Declarative + WASM, grants, re-consent, audit | No SDK, registry, signing, or JS tier |
| Sync | Partial (experimental) | CRDT merge, shared folder, refusals | No deletion/rename/attachments, relay, E2EE, status UI |
| Accessibility | Partial | Keyboard shortcuts, focusable controls | No formal audit, screen-reader test, reduced-motion pass |
| macOS runtime | Ready for dev | Launches under CSP; local build | No signing, notarization, installer, updater |
| Windows runtime | Missing | Builds in principle | No CI runner, no manual verification, no signing |
| Linux runtime | Partial | `cargo check` in CI | No packaged build or runtime test |
| Crash recovery | Partial | Atomic writes, resumable index | No kill-mid-write test, no recovery UI |
| Backup/restore | Missing | Files are the backup | No in-app export/restore command |
| Performance | Ready (core) | 111 ms open, 17 ms search p95, 60 MB RSS | No UI paint/editor benchmark, one OS only |

**Desktop 1.0 blockers:** rename/move/delete; tabs/splits; properties UI;
attachments; search scoping; sync deletion/rename or removal from the release;
backup/export; macOS signing/notarization; Windows verification; accessibility
pass; updater or a documented manual update path.

## 2. Mobile readiness

| Area | Status | Evidence | Gap |
|---|---|---|---|
| Android build | Ready (preview) | arm64 debug + signed release APK, ~38 MB | x86_64/armeabi-v7a not shipped; Play AAB not published |
| Android runtime | Partial | Welcome, sample Helio folder, drawer, edit/autosave, restart on emulator | No physical-device QA, no tablet layout, no SAF import |
| Android sync | Missing | Sync settings hidden on mobile | No folder picker or relay |
| Android distribution | Partial | GitHub pre-release APK, sideload; in-app update check opens the signed APK | Local preview key, no Play listing, no silent install |
| iOS | Missing | None | Everything |
| Native shells | Missing | Webview preview only | Kotlin/Compose and SwiftUI shells over UniFFI |

**Mobile is a preview, not a release.** Do not describe it as a mobile app in
store or marketing language. The recorded long-term plan is native shells; the
webview build exists to test the shared core and UI on a real device.

## 3. Testing

| Layer | Status | Coverage |
|---|---|---|
| Rust unit/integration | Ready | 76 tests: parse, index, search, graph, watch, security, sync, plugins |
| Security regressions | Ready | Traversal, absolute/drive paths, symlink escapes, hidden/`.helio` paths, CSS sanitizer, oversized bundles |
| Sync | Partial | Merge, refusal on divergent fresh replica, deletion no-wipe, traversal; no kill/interrupt or multi-device clock tests |
| Frontend | Missing | No unit, component, or E2E tests; manual verification only |
| Performance | Ready (core) | Deterministic 1k/10k/50k suites + nightly gate |
| UI performance | Missing | No measurement of paint, editor keystroke latency, or webview memory |
| Cross-platform | Partial | macOS local; Ubuntu + macOS CI; no Windows runtime |
| Accessibility | Missing | No automated or manual audit |
| Fuzzing | Missing | Parser and import paths are high-value targets |
| Upgrade/migration | Missing | Schema refusal tested; no version-to-version migration test |

**Minimum before 1.0:** frontend smoke/E2E for open→edit→save→search; a
kill-mid-write recovery test; a two-device sync test with delete/rename; an
accessibility audit; one Windows and one Linux runtime pass.

## 4. Distribution and signing

| Item | Status | Notes |
|---|---|---|
| macOS `.app`/`.dmg` | Partial | Local build works; no Developer ID signing or notarization |
| Windows `.msi`/`.exe` | Missing | No signed installer; SmartScreen will warn |
| Linux `.deb`/AppImage | Missing | No package or runtime verification |
| Android APK | Preview | Signed with `~/.android/helio-preview.jks`; key is local and not a release key |
| Android AAB | Built | Not uploaded; Play signing not configured |
| Auto-update | Partial | Signed Tauri updater configured for macOS/Windows/AppImage; Android preview checks GitHub APK and opens the download; release workflow added. Not yet exercised end to end after publishing a release; OS code signing still missing. |
| Release notes | Partial | GitHub releases exist; no changelog discipline |
| Crash reporting | Missing | Deliberate: no telemetry. Users must report manually |

**Do not distribute a 1.0 build without:** platform signing, a documented
install/uninstall path, a checksum, and either a working updater or an explicit
"check for updates manually" policy.

## 5. Documentation

| Document | Status |
|---|---|
| README | Ready; accurate about alpha and missing features |
| STRATEGY | Ready; some sections superseded and marked |
| BENCHMARKS | Ready; method, results, and limits |
| TECHNICAL_AUDIT | Ready (this audit) |
| PRODUCT_VISION | Ready |
| COMPETITIVE_ANALYSIS | Ready; dated sources |
| PRODUCT_ROADMAP | Ready |
| SECURITY_AND_PRIVACY | Ready; separates implemented from planned |
| COMMERCIAL_STRATEGY | Ready; hypotheses labelled |
| RELEASE_READINESS | Ready (this document) |
| Plugin author guide | Missing |
| User guide / migration guide | Missing |
| API documentation | Partial (rustdoc comments, no generated site) |
| Incident/response runbook | Missing |

## 6. Security and privacy release gate

- [x] `cargo audit` clean of vulnerabilities on both lockfiles.
- [x] `npm audit --omit=dev` clean.
- [x] Path confinement and symlink tests.
- [x] Plugin capability checks and CSS sanitizer tests.
- [x] CSP present and app renders under it.
- [x] No telemetry or network calls.
- [ ] CSP without `'unsafe-inline'`.
- [ ] Independent review or fuzzing.
- [ ] Signed update channel.
- [ ] Documented incident response and disclosure SLA (policy exists; runbook
      missing).
- [ ] Encrypted sync (not implemented; do not claim).

## 7. Release checklist

**Alpha (current):**

- [x] Public repository, licences, privacy/security policies.
- [x] CI green; nightly performance gate.
- [x] macOS dev build; signed Android preview APK.
- [x] Honest README and known-limits documentation.
- [ ] Sync labelled experimental in the UI.
- [ ] Backup/export command.

**Desktop beta:**

- [ ] P0 roadmap complete (file ops, sync deletion/rename or removal, backup,
      crash tests).
- [ ] Tabs/splits, properties, attachments.
- [ ] Search scoping and saved searches.
- [ ] Frontend E2E tests.
- [ ] macOS signing/notarization; Windows and Linux runtime passes.
- [ ] Accessibility audit.
- [ ] Migration guide from Obsidian.

**Desktop 1.0:**

- [ ] No known data-loss path in create/edit/rename/move/delete/sync/restore.
- [ ] Signed installers for macOS, Windows, Linux.
- [ ] Update mechanism or explicit manual policy.
- [ ] Performance gate on at least two platforms.
- [ ] Security review documented; residual risks published.
- [ ] Support and refund process defined.
- [ ] Commercial terms and privacy policy reviewed for launch regions.

## 8. Go/no-go summary

| Question | Answer |
|---|---|
| Can a user safely store real notes today? | Yes, if they back up and avoid sync. Local editing is atomic and the index is disposable. |
| Can a user rely on sync today? | No. It is alpha: no deletion/rename propagation, no relay/E2EE, no status UI. |
| Is the performance claim defensible? | Yes, for the measured core on the stated machine; not yet for UI rendering or other OSes. |
| Is the security claim defensible? | Partially: confinement and plugin isolation are tested; no audit, CSP is weakened by inline allowances. |
| Is it ready for a paid launch? | No. Finish P0, ship signed builds, and run sync with design partners first. |
| Is the Android build ready for users? | As a preview only, with a local signing key and no update path. |
