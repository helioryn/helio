#!/usr/bin/env python3
"""Generate an offline Helio Pro licence token with the private Ed25519 key.

The private key must never be committed. Keep it in a password manager or
secret manager and run this script only on a trusted machine.

Example:
  python3 tools/license_gen.py --id lic_acme_001 \
      --entitlements split,unlinked,saved-searches --updates-days 365
"""
import argparse
import base64
import json
import os
import subprocess
import tempfile
import time
from pathlib import Path


def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--key",
        default=os.path.expanduser("~/.tauri/helio-license-private.pem"),
        help="Ed25519 private key PEM",
    )
    parser.add_argument("--id", default=f"lic_{int(time.time())}")
    parser.add_argument(
        "--entitlements",
        default="split,unlinked,saved-searches",
        help="comma-separated entitlement names",
    )
    parser.add_argument("--updates-days", type=int, default=365)
    parser.add_argument(
        "--expires-days",
        type=int,
        default=0,
        help="0 means perpetual; otherwise a subscription-style expiry",
    )
    parser.add_argument("--out", help="write the token to this file")
    args = parser.parse_args()

    key = Path(args.key).expanduser()
    if not key.is_file():
        raise SystemExit(f"private key not found: {key}")

    now = int(time.time() * 1000)
    entitlements = [item.strip() for item in args.entitlements.split(",") if item.strip()]
    payload = {
        "v": 1,
        "id": args.id,
        "edition": "pro",
        "entitlements": entitlements,
        "issued_at_ms": now,
        "updates_until_ms": now + args.updates_days * 86_400_000
        if args.updates_days > 0
        else None,
        "expires_at_ms": now + args.expires_days * 86_400_000
        if args.expires_days > 0
        else None,
    }
    data = json.dumps(payload, separators=(",", ":")).encode("utf-8")
    with tempfile.NamedTemporaryFile() as payload_file:
        payload_file.write(data)
        payload_file.flush()
        proc = subprocess.run(
            [
                "openssl",
                "pkeyutl",
                "-sign",
                "-rawin",
                "-inkey",
                str(key),
                "-in",
                payload_file.name,
            ],
            capture_output=True,
            check=False,
        )
    if proc.returncode != 0:
        raise SystemExit(proc.stderr.decode("utf-8", "replace") or "signing failed")
    if len(proc.stdout) != 64:
        raise SystemExit(f"unexpected signature length: {len(proc.stdout)}")

    token = f"{b64url(data)}.{b64url(proc.stdout)}"
    if args.out:
        Path(args.out).write_text(token + "\n")
        print(f"wrote {args.out}")
    else:
        print(token)


if __name__ == "__main__":
    main()
