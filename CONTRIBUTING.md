# Contributing

Helio is pre-1.0. The most useful contributions right now are in the core,
benchmarks and desktop shell. Please open an issue before a large change; small
fixes can go straight to a pull request.

## Ground rules

- **No telemetry, analytics, ads or phone-home code.** Privacy is a hard
  constraint, not a preference.
- Keep the editor, files, search, graph and plugin installation ungated.
- Notes stay plain Markdown. Never write proprietary syntax into `.md`.
- Do not commit generated vaults, screenshots of personal notes, or local paths.

## Build and test

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Desktop shell:

```sh
cd apps/desktop
npm install
npm run build
cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo test
```

Performance changes should include a benchmark:

```sh
make gen-50k
make bench
make gate
```

Attach the JSON from `bench/out/` and say which machine produced it.

## Licensing of contributions

By submitting a pull request you agree to licence your contribution under the
licence of the component it touches: Apache-2.0 for `crates/`, FSL-1.1-ALv2 for
`apps/`. See [`LICENSING.md`](LICENSING.md).

## Security and privacy

Report vulnerabilities privately per [`SECURITY.md`](SECURITY.md). Read
[`PRIVACY.md`](PRIVACY.md) before adding any feature that could send data
anywhere; it must be opt-in, documented, and off by default.

## Commit style

Focused commits with a sentence explaining the why, not just the what. Tests for
behaviour changes. No generated files.
