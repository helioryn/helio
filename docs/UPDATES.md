# Updates

Helio updates on every platform it ships on. The mechanism differs because the
platforms differ; no platform is left with a dead "check for updates" button.

| Platform | Mechanism | User experience | Status |
|---|---|---|---|
| macOS | Tauri updater, signed `.app.tar.gz` | In-app check, signature verification, download, restart | Implemented; needs Developer ID signing for a trusted install |
| Windows | Tauri updater, NSIS `.nsis.zip` | In-app check, signature verification, install, restart | Implemented; OS code signing still recommended |
| Linux | Tauri updater, AppImage | In-app check, signature verification, download, restart | Implemented for AppImage; `.deb`/`.rpm` users update through their package manager |
| Android | GitHub Releases APK | In-app check, opens the signed APK in the browser, Android confirms install | Implemented for the sideload preview; Play builds update through Play |
| iOS | App Store | Store update | No iOS build yet; when one exists, the App Store owns updates |

## Desktop

- `tauri-plugin-updater` with a minisign public key in
  `apps/desktop/src-tauri/tauri.conf.json`.
- Endpoint: `https://github.com/helioryn/helio/releases/latest/download/latest.json`.
- `bundle.createUpdaterArtifacts` is enabled, so a release build produces the
  bundle and its `.sig`.
- The app checks five seconds after launch when **Settings → Updates → Check
  automatically** is on (default), and offers a manual **Check now**.
- Automatic checks are quiet: an available update becomes a toast with an
  **Install** action. Manual checks show the version and release notes and ask
  before downloading.
- Unsaved notes are saved before an update; a failed save aborts the update.
- The updater verifies the signature before installing. An unsigned or modified
  artifact is refused.
- **Linux caveat:** Tauri's self-updater replaces an AppImage. A `.deb`/`.rpm`
  installation must be updated by the package manager, so the release should
  direct distro users there rather than promise an in-app replacement.

## Release automation

`.github/workflows/release.yml` runs on a `v*` tag and builds:

- macOS `aarch64-apple-darwin`
- macOS `x86_64-apple-darwin`
- Linux `x86_64-unknown-linux-gnu`
- Windows `x86_64-pc-windows-msvc`
- Android arm64 APK (when Android signing secrets exist, after the desktop
  matrix finishes)

`tauri-action` signs the updater artifacts, merges `latest.json` across the
matrix, and attaches the bundles to a **draft** GitHub release. Publishing the
draft is the deliberate go-live step; `releases/latest` only serves a published
release. `retryAttempts` is set because parallel matrix jobs can race on
`latest.json`.

Required repository secrets:

- `TAURI_SIGNING_PRIVATE_KEY` — minisign private key generated with
  `tauri signer generate`. The public key is in `tauri.conf.json`.
- `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`,
  `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` — the signed APK.

The private keys are never committed. The updater private key generated for this
repository is stored outside the repository and in the
`TAURI_SIGNING_PRIVATE_KEY` GitHub secret; back it up securely. Losing it means
existing installs cannot verify future updates. The Android keystore is likewise
stored outside the repository and in repository secrets.

## Android preview

- `checkAndroidUpdate` reads the public GitHub releases API, ignores drafts and
  non-APK assets, extracts the semver from the asset name (`helio-<version>-android…apk`),
  and compares it numerically with the installed version.
- The download URL is opened with the system browser. Android asks the user to
  confirm installing an unknown app; Helio cannot silently replace its own APK,
  and should not try to.
- The user's Helio folder is untouched by an APK update.
- Play-distributed builds must use Play updates; self-updating a Play build is
  against policy.

## iOS

There is no iOS build. When one exists, App Store review and StoreKit own
updates. An app cannot sideload or silently replace itself on iOS.

## Privacy

Update checks send the request to GitHub (or the signed desktop manifest host):
app version, operating system/architecture, and the network metadata inherent in
any HTTPS request. They do **not** send notes, file names, search terms, vault
contents or a user identifier. The check is on by default on desktop and Android
and can be disabled in Settings; a manual check still works when off.

An update download is a normal HTTPS transfer from GitHub. No analytics or
install ID is added.

## Publishing a release

1. Bump the version in `apps/desktop/src-tauri/tauri.conf.json`,
   `apps/desktop/package.json` and `apps/desktop/src-tauri/Cargo.toml`.
2. Run the full checks (`cargo test --workspace`, desktop clippy/test, `npm test`,
   `npm run build`).
3. Commit, then push a tag that matches the version, e.g.
   `git tag v0.1.1 && git push origin v0.1.1`.
4. Wait for the release workflow. It creates a **draft** release with macOS
   arm64/x64, Linux x64, Windows x64 and an Android arm64 APK.
5. Inspect the assets and `latest.json` (every platform entry must have a
   signature and URL). Publish the draft.
6. Verify
   `https://github.com/helioryn/helio/releases/latest/download/latest.json`
   returns the new version, then exercise an actual update on one desktop
   platform before announcing it.

Do not tag without bumping the version: the updater compares the configured
version, not the tag name.

## What is not claimed

- The update channel is not independently audited.
- macOS and Windows installers are not code-signed yet; the updater signature
  proves the artifact came from Helio, but the OS may still warn on first
  install.
- A published release has not yet been exercised end to end on all three desktop
  platforms. That is the next release-engineering task, and it must be done
  before calling the updater production-ready.
