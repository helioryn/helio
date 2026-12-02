# Android preview

The desktop Tauri app can also be built for Android as a **development
preview**. It is the same webview UI and the same Rust core, wrapped in a Tauri
Android shell.

This is **not** the final mobile architecture. `docs/STRATEGY.md` calls for a
native Kotlin + Compose shell over the shared core through UniFFI, because a
phone webview reproduces Obsidian's worst mobile complaint. Use this preview to
exercise the core and the UI on a device; do not judge final mobile startup by
it.

## What works in the preview

- The sample Helio folder, created in app-specific external storage
  (`Android/data/com.helio.app/files/Documents/Helio`; Android may hide that
  folder from file managers).
- Editing, live preview, search, the folder drawer, quick open, backlinks, the
  local graph, wiki links and declarative/WASM plugins.
- Everything local: no account, no telemetry, no background network traffic.

## What does not

- **Choosing an existing vault folder.** Android's Storage Access Framework
  returns content URIs, not filesystem paths; the core cannot open them yet. The
  mobile welcome offers only the sample Helio folder.
- **The sync folder.** It is a desktop feature until a mobile transport exists.
- **Close-request handling and desktop menus.** The OS owns the app lifecycle.
- The sample lives in app-specific storage, not your Documents folder. Deleting
  the app deletes it.

## Prerequisites

- Java 17
- Android SDK (`platform-tools`, `platforms;android-35` or newer,
  `build-tools;35.0.0`)
- NDK `27.0.12077973` (the version Tauri's template expects)
- Rust targets: `aarch64-linux-android` (phones and Apple-silicon emulators),
  `x86_64-linux-android` (Intel emulators), optionally `armv7-linux-androideabi`

```sh
sdkmanager "ndk;27.0.12077973" "platforms;android-35"
rustup target add aarch64-linux-android x86_64-linux-android
```

## Build

The Android project is generated once and committed under
`apps/desktop/src-tauri/gen/android`.

```sh
cd apps/desktop
npx tauri android init        # only if gen/android is missing

# Release APK: the one to put on a phone (~37 MB)
npx tauri android build --target aarch64

# Debug APK: faster to build, very large (~950 MB with symbols)
npx tauri android build --debug --target aarch64
```

Release builds are signed when `gen/android/keystore.properties` exists (it is
gitignored). This checkout has a local preview key at
`~/.android/helio-preview.jks`; keep it if you want to update the installed app.
Without the file, the build produces an unsigned APK that will not install.
This is a preview key, not a Play Store distribution key: the APK is for
sideload testing, not a store submission.

## Install

With USB debugging enabled, or an emulator running:

```sh
adb devices
adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk
```

On the phone, enable Developer options (tap **Build number** seven times) and
**USB debugging**, then accept the RSA prompt. For wireless debugging, use
**Pair device with pairing code** and `adb pair` / `adb connect`. Alternatively,
copy the APK to the phone and open it, allowing installs from that file manager.

The sample lives at
`Android/data/com.helio.app/files/Documents/Helio`; Android may hide that folder
from file managers, but the app owns it.

For iterative work, `npx tauri android dev` runs the Vite dev server, builds and
installs on the connected device.

The debug APK is large (~950 MB) because it carries unoptimised Rust plus debug
symbols; use the ~37 MB release APK for a phone. The release build is also the
only meaningful performance signal.

The generated project pins `compileSdk`/`targetSdk` to 36. Tauri's template
defaults to 37; raise both if your SDK has the newer platform.

Verified on an arm64 Android 16 emulator: welcome, sample vault, drawer
navigation, live preview, editing with autosave, restart, and a signed release
APK (activity start ~390 ms on the emulator).

## Updates

Settings → Updates checks the public GitHub release feed for a newer
`helio-<version>-android*.apk`. If one exists, Helio opens the signed APK in the
browser; Android asks you to confirm the install. The app never silently replaces
its own APK. Play-distributed builds must update through Play instead.

The check reads the releases API only, ignores drafts and non-APK assets, and
sends no notes or file names. Automatic checks can be turned off in Settings.

## Later

The native shell will share `helio-core` through UniFFI and add SAF import,
share-sheet capture and a mobile sync transport. Those are separate projects,
not patches to this preview.
