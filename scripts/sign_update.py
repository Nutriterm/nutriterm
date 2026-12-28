#!/usr/bin/env python3
"""Prepare a signed update for an approved, final release artifact."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile


# Keep these names in step with Product::artifact in src/signed_release.rs.
ARTIFACTS = {
    "desktop": {
        "linux-x64-deb": "nutriterm-desktop_{}_amd64.deb",
        "linux-x64-rpm": "nutriterm-desktop-{}-1.x86_64.rpm",
        "linux-x64-portable": "Nutriterm-{}-Linux-x64",
        "macos-arm64": "Nutriterm-{}-macOS-arm64.zip",
        "windows-x64": "Nutriterm-{}-Windows-x64-Setup.exe",
    },
    "terminal": {
        "linux-x64": "nutriterm-{}-x86_64-unknown-linux-gnu.tar.gz",
        "macos-arm64": "nutriterm-{}-aarch64-apple-darwin.tar.gz",
    },
    "server": {"linux-x64": "nutriterm-server-{}-x86_64-unknown-linux-gnu.tar.gz"},
}
TARGETS = sorted({target for targets in ARTIFACTS.values() for target in targets})
MAX_SIZE = 256 * 1024 * 1024
# RFC 8410 Ed25519 SubjectPublicKeyInfo, followed by the raw 32-byte key.
ED25519_SPKI = bytes.fromhex("302a300506032b6570032100")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def openssl(*args):
    return subprocess.run(["openssl", *args], check=True, capture_output=True).stdout


def validate(args):
    version, artifact = args.version, args.artifact
    require(re.fullmatch(r"(?:0|[1-9][0-9]{0,19})(?:\.(?:0|[1-9][0-9]{0,19})){2}", version)
            and all(int(part) < 2**64 for part in version.split(".")),
            "Expected a stable version such as 1.2.3")
    expected = ARTIFACTS[args.product].get(args.target)
    require(expected, f"The {args.product} app has no {args.target} package")
    require(artifact.name == expected.format(version),
            "Package name does not match the selected product, version and target")
    require(artifact.is_file() and not artifact.is_symlink(), "Choose a regular package file")
    require(re.fullmatch("[0-9a-f]{64}", args.sha256), "Expected a lowercase SHA-256 digest")
    digest = hashlib.sha256()
    with artifact.open("rb") as stream:
        size = os.fstat(stream.fileno()).st_size
        require(1 <= size <= MAX_SIZE, "Package must be between 1 byte and 256 MiB")
        total = 0
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            total += len(chunk)
            require(total <= size, "Package grew while reading")
            digest.update(chunk)
    require(total == size and digest.hexdigest() == args.sha256, "Package digest mismatch")
    pinned = os.environ.get("NUTRITERM_UPDATE_PUBLIC_KEY", "")
    require(re.fullmatch("[0-9a-f]{64}", pinned), "Set NUTRITERM_UPDATE_PUBLIC_KEY to the build pin")
    require(args.key.is_file(), "Choose a local PEM signing key")
    public = openssl("pkey", "-in", args.key.absolute(), "-inform", "PEM", "-pubout", "-outform", "DER")
    require(public == ED25519_SPKI + bytes.fromhex(pinned), "Expected the pinned Ed25519 signing key")
    return size, public


def sign(args, output, size, public):
    metadata = dict(version=args.version, target=args.target, artifact=args.artifact.name,
                    size=size, sha256=args.sha256)
    every_device = args.sync_change == "yes"
    # The signed payload has a fixed order and final newline independent of JSON formatting.
    # It names the product, so no app accepts a package signed for another one.
    payload = f"nutriterm-{args.product}-v1\n" + "{version}\n{target}\n{artifact}\n{size}\n{sha256}\n"
    if every_device:
        payload += "every-device\n"
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        work = Path(tmp)
        message = work / "message"
        message.write_bytes(payload.format(**metadata).encode("utf-8"))
        signature = openssl("pkeyutl", "-sign", "-rawin", "-inkey", args.key.absolute(),
                            "-keyform", "PEM", "-in", message)
        require(len(signature) == 64, "Unexpected Ed25519 signature length")
        (work / "public.der").write_bytes(public)
        (work / "signature").write_bytes(signature)
        openssl("pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
                "-inkey", work / "public.der", "-sigfile", work / "signature", "-in", message)
        if every_device:
            metadata["every_device"] = True
        metadata["signature"] = signature.hex()
        result = work / "metadata"
        result.write_bytes(json.dumps(metadata, separators=(",", ":")).encode("utf-8"))
        # Publish the complete file in one step, even if another operator raced us.
        os.link(result, output)


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, allow_abbrev=False,
        epilog="Requires OpenSSL 3 and NUTRITERM_UPDATE_PUBLIC_KEY set to the app's "
               "pinned Ed25519 public key (64 lowercase hex digits). Nothing is uploaded.")
    parser.add_argument("--version", required=True, help="stable version, e.g. 1.2.3")
    parser.add_argument("--product", required=True, choices=ARTIFACTS)
    parser.add_argument("--target", required=True, choices=TARGETS)
    parser.add_argument("--sha256", required=True, help="independently approved package SHA-256")
    parser.add_argument("--sync-change", required=True, choices=("yes", "no"),
                        help="the answer from check_sync_change.py: yes warns people to update every device")
    parser.add_argument("--key", required=True, type=Path, help="local Ed25519 private PEM path")
    parser.add_argument("--sign", action="store_true", help="sign and write a new sidecar beside the package")
    parser.add_argument("artifact", type=Path, help="final platform package")
    args = parser.parse_args()
    output = args.artifact.parent / f"nutriterm-{args.product}-{args.target}.update.json"
    try:
        require(not os.path.lexists(output), "Update metadata already exists")
        size, public = validate(args)
        if not args.sign:
            print(f"Dry run passed for {args.artifact.name} ({size} bytes). Use --sign to write {output.name}.")
            return
        sign(args, output, size, public)
        print(f"Verified and wrote {output.name}")
    except subprocess.CalledProcessError:
        parser.error("OpenSSL could not load the signing key, sign or verify. Use OpenSSL 3 with an Ed25519 PEM.")
    except (OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
