#!/usr/bin/env python3
"""Writes update.txt, which tells the app what a release holds. CI runs it.

    INUPM_UPDATE_KEY="$(cat key.pem)" scripts/sign_update.py FOLDER BUILD SERVER

The first line is the Ed25519 signature of everything after it, in hex digits. The
app believes nothing without it: see crates/app/src/update/release.rs.
"""

import hashlib
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

FILES = {
    "macos-arm64": "inupm-macos-arm64.zip",
    "windows-x64": "inupm-windows-x64.exe",
    "linux-x64": "inupm-linux-x64.tar.gz",
}


def describe(path: Path) -> dict:
    with path.open("rb") as file:
        digest = hashlib.file_digest(file, "sha256").hexdigest()
    return {"name": path.name, "size": path.stat().st_size, "sha256": digest}


def sign(words: bytes, key: str) -> bytes:
    with tempfile.TemporaryDirectory() as folder:
        secret, message = Path(folder, "key.pem"), Path(folder, "message")
        secret.touch(mode=0o600)
        secret.write_text(key)
        message.write_bytes(words)
        command = ["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", secret, "-in", message]
        signature = subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout
    if len(signature) != 64:
        sys.exit("INUPM_UPDATE_KEY is no Ed25519 key")
    return signature


def main() -> None:
    folder, build, server = Path(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
    files = {system: describe(folder / name) for system, name in FILES.items()}
    release = {"build": build, "server": server, "files": files}
    words = json.dumps(release, separators=(",", ":")).encode()
    signature = sign(words, os.environ["INUPM_UPDATE_KEY"])
    (folder / "update.txt").write_bytes(signature.hex().encode() + b"\n" + words)


main()
