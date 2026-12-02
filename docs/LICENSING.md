# Licensing

Helio has two local editions:

- **Helio Free** — the local editor, files, search, graph, plugins, backup and
  import/export.
- **Helio Pro** — the same app with the advanced local workspace unlocked:
  split preview, saved searches, unlinked mentions, and future Pro modules.

Hosted sync, teams and publishing are separate services with their own
accounts and costs. A local Pro licence never gates the user's notes.

## How activation works

The app ships with a public Ed25519 key. A licence is a compact token:

```
base64url(payload-json).base64url(ed25519-signature)
```

The payload contains:

```json
{
  "v": 1,
  "id": "lic_owner_001",
  "edition": "pro",
  "entitlements": ["split", "unlinked", "saved-searches"],
  "issued_at_ms": 1796000000000,
  "updates_until_ms": 1827536000000,
  "expires_at_ms": null
}
```

Verification is offline. No account, network request or phone-home is needed for
a perpetual licence. The token is stored in the app config directory, not in the
notes folder. Removing it returns the app to Helio Free without touching notes.

`updates_until_ms` is an update window, not a feature expiry: an installed Pro
version keeps working. `expires_at_ms` is for subscription-style licences and
is checked on activation/startup.

## Generating a licence

The private key is **not in this repository**. Keep it in a password manager or
secret manager and use the generator on a trusted machine:

```sh
python3 tools/license_gen.py \
  --id lic_customer_001 \
  --entitlements split,unlinked,saved-searches \
  --updates-days 365 \
  --out licence.txt
```

Send the token. The customer pastes it into **Settings → Licence → Import
licence…**. For subscriptions, add `--expires-days 365`.

To make the generator available to a store, put the same signing operation
behind a private webhook: payment succeeds → sign payload → email token.

## Key handling

- Public key: compiled into `apps/desktop/src-tauri/src/license.rs`.
- Private key: `~/.tauri/helio-license-private.pem` on the development machine.
- Never commit the private key, paste it into an issue, or put it in CI logs.
- Back it up. If it is lost, existing licences still verify, but new ones cannot
  be signed with that key. Rotate by adding a second accepted public key and a
  `key_id` field before the next major licence format.

## Enforcement reality

A local licence is a contract and a speed bump, not strong DRM. The premium code
is compiled into the app, so a determined user can patch the check. Do not build
elaborate obfuscation. The durable paid value is hosted sync, teams, publishing,
hosted AI and ongoing updates.

## Testing

- `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml license` covers
  signature, tampering, expiry, unknown versions and editions.
- Generate a token with `tools/license_gen.py`, import it in Settings, and verify
  that split preview, saved searches and unlinked mentions unlock.
- Remove the licence and verify the app returns to Free without changing notes.
