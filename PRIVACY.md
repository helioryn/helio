# Privacy

Helio is local-first by design. There is **no account, no telemetry, no
analytics, no crash reporting, and no background network traffic**.

## On your device

- Your notes and attachments, the `.helio/` index, sync state, installed plugins
  and settings.
- Search, the link graph and (planned) on-device AI run on the device.
- Deleting the app leaves your Markdown. Deleting `.helio/` removes only derived
  data, sync state and installed plugins; your notes remain.

## What can leave the device

Only through an action you take:

- **A sync folder you choose.** If you point Settings → Sync at an iCloud,
  Dropbox or network folder, your operating system or cloud provider copies the
  snapshot JSON there. Helio does not operate or see that service. The planned
  hosted relay is end-to-end encrypted and opt-in.
- **A plugin with a network capability.** Plugins are inert until you grant
  capabilities for this compendium. A plugin can only reach `net:<host>` if that
  capability is granted; grants are visible in Settings → Plugins and capability
  checks and denials are written to `.helio/plugins/audit.log`. The shipped
  tiers are declarative (no code) and WASM (no WASI and no network import at all
  yet).
- **Future hosted features** (sync relay, publish, hosted AI): opt-in, described
  per feature, and never required for the editor, files, search, graph or plugin
  installation.

Nothing is sent to the project. There is no project server in this repository.

## Data we hold

None. There is no Helio account and no backend in this repository. If you use a
self-hosted or future hosted relay, that operator's policy applies; the relay is
designed so it stores ciphertext it cannot read.

## Deleting your data

Delete the compendium folder to remove everything. Delete `.helio/` to remove the
index, sync state and plugins while keeping your Markdown. Uninstalling the app
removes neither.

## Children

Helio is a general-purpose note-taking tool, not directed at children, and it
collects no personal information from anyone.

## Contact

Open a non-sensitive issue for questions. Report vulnerabilities through the
private process in [`SECURITY.md`](SECURITY.md), not a public issue.

_Last updated: 2026-11-28._
