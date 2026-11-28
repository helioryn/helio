# Licensing

Helio is source-available. Different parts carry different terms, because the
core is meant to be reusable while the application funds the work.

| Path | Licence | Why |
|---|---|---|
| `crates/helio-core`, `crates/helio-bench` | **Apache-2.0** (`LICENSE-APACHE`) | The parser, index, sync and plugin host are a public good; third parties can build on them. |
| `apps/desktop` (Tauri shell, frontend, icons) | **FSL-1.1-ALv2** (`LICENSE`, `LICENSE-FSL-1.1-ALv2.md`) | Source-available, no competing use, becomes Apache-2.0 two years after each release. |
| Documentation and the repository root | FSL-1.1-ALv2 unless a directory says otherwise | Product documentation. |
| Sync / publish / teams server (not in this repository) | Proprietary | The hosted service that funds development. |
| The Helio name, logo and app icon | Trademark reserved; forks must rename | Avoid confusion about what is official. |

Unless a file or directory states otherwise, follow the table above.

## What FSL means in practice

FSL is **source-available**, not OSI-open. You can read, modify, and use Helio
privately, and you can redistribute it for non-competing purposes. You may not
ship a commercial product or service that substitutes for Helio. Two years after
each release, that release automatically becomes Apache-2.0. The full text is in
`LICENSE`, and it is not legal advice.

## The plugin SDK

The plugin SDK and themes will be **Apache-2.0 regardless of the application
licence**. An ecosystem dies behind a restrictive SDK licence, and the plugin
tiers are the trust differentiator. No SDK is published yet.

## Dependencies

Third-party crates and npm packages remain under their own licences. See
`Cargo.lock` and `apps/desktop/package-lock.json` for the exact set. The icon is
original to this project.

## Contributions

Contributions to `crates/` are accepted under Apache-2.0; contributions to
`apps/` are accepted under FSL-1.1-ALv2. By opening a pull request you agree to
licence your contribution under the licence of the component it touches. See
`CONTRIBUTING.md`.
