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

- The sample compendium, created in app-specific external storage
  (`Android/data/com.helio.app/files/Documents/Helio`; Android may hide that
  folder from file managers).
- Editing, live preview, search, the folder drawer, quick open, backlinks, the
  local graph, wiki links and declarative/WASM plugins.
- Everything local: no account, no telemetry, no background network traffic.

## What does not

- **Choosing an existing vault folder.** Android's Storage Access Framework
  returns content URIs, not filesystem paths; the core cannot open them yet. The
  mobile welcome offers only the sample compendium.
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
npx tauri android build --debug --target aarch64
```

The debug APK is signed with the Android debug keystore, so it installs on a
phone with "install unknown apps" allowed. It is not for distribution.

## Install

With USB debugging enabled, or an emulator running:

```sh
adb devices
adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

For iterative work, `npx tauri android dev` runs the Vite dev server, builds and
installs on the connected device.

The debug APK is large (~480 MB) because it carries unoptimised Rust plus debug
symbols. A release build needs a signing keystore and is the right way to judge
mobile performance; this preview is for functional testing.

The generated project pins `compileSdk`/`targetSdk` to 36. Tauri's template
defaults to 37; raise both if your SDK has the newer platform.

Verified on an arm64 Android 16 emulator: welcome, sample vault, drawer
navigation, live preview, editing with autosave, and re-opening after restart.

## Later

The native shell will share `helio-core` through UniFFI and add SAF import,
share-sheet capture and a mobile sync transport. Those are separate projects,
not patches to this preview.
