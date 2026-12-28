"""Exercise the operator CLI with throwaway keys and synthetic packages."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().with_name("sign_update.py")
CONTENTS = b"example package"
DIGEST = hashlib.sha256(CONTENTS).hexdigest()


def openssl(*args):
    return subprocess.run(["openssl", *args], check=True, capture_output=True).stdout


class SignUpdate(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="update signing ")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.key = self.root / "private.pem"
        self.pub = self.root / "public.pem"
        openssl("genpkey", "-algorithm", "ED25519", "-out", self.key)
        openssl("pkey", "-in", self.key, "-pubout", "-out", self.pub)
        self.pin = openssl("pkey", "-pubin", "-in", self.pub, "-outform", "DER")[-32:].hex()
        self.artifact = self.root / "Nutriterm-1.2.3-Linux-x64"
        self.artifact.write_bytes(CONTENTS)
        self.output = self.root / "nutriterm-desktop-linux-x64-portable.update.json"

    def cli(self, *extra, artifact=None, version="1.2.3", target="linux-x64-portable",
            product="desktop", digest=DIGEST, pin=None, key=None, sync="no", ok=True):
        env = dict(os.environ, NUTRITERM_UPDATE_PUBLIC_KEY=self.pin if pin is None else pin)
        result = subprocess.run(
            [sys.executable, SCRIPT, "--version", version, "--product", product, "--target", target,
             "--sha256", digest, "--sync-change", sync, "--key", key or self.key, *extra, artifact or self.artifact],
            env=env, capture_output=True, stdin=subprocess.DEVNULL)
        self.assertNotIn(self.pin.encode(), result.stdout + result.stderr)
        self.assertNotIn(b"PRIVATE KEY", result.stdout + result.stderr)
        self.assertEqual(result.returncode, 0 if ok else 2, result.stderr)
        return result

    def test_dry_run_and_explicit_signing(self):
        self.assertIn(b"Dry run passed", self.cli().stdout)
        self.assertFalse(self.output.exists())
        self.cli("--sig", ok=False)
        self.assertFalse(self.output.exists())
        self.cli("--sign")
        saved = self.output.read_bytes()
        self.assertNotIn(b" ", saved)
        data = json.loads(saved)
        sig = data.pop("signature")
        self.assertRegex(sig, r"^[0-9a-f]{128}$")
        self.assertEqual(data, dict(version="1.2.3", target="linux-x64-portable",
                                    artifact=self.artifact.name, size=len(CONTENTS), sha256=DIGEST))
        message, signature = self.root / "message", self.root / "signature"
        signature.write_bytes(bytes.fromhex(sig))
        payload = (f"nutriterm-desktop-v1\n1.2.3\nlinux-x64-portable\nNutriterm-1.2.3-Linux-x64\n"
                   f"{len(CONTENTS)}\n{DIGEST}\n").encode("utf-8")
        message.write_bytes(payload)
        verify = ("pkeyutl", "-verify", "-rawin", "-pubin", "-inkey", self.pub,
                  "-in", message, "-sigfile", signature)
        openssl(*verify)
        message.write_bytes(payload.rstrip())
        with self.assertRaises(subprocess.CalledProcessError):
            openssl(*verify)
        self.cli(ok=False)
        self.cli("--sign", ok=False)
        self.assertEqual(self.output.read_bytes(), saved)
        self.assertEqual(self.artifact.read_bytes(), CONTENTS)

    def test_a_sync_change_is_signed(self):
        self.cli("--sign", sync="yes")
        data = json.loads(self.output.read_bytes())
        self.assertIs(data["every_device"], True)
        message, signature = self.root / "message", self.root / "signature"
        signature.write_bytes(bytes.fromhex(data["signature"]))
        payload = (f"nutriterm-desktop-v1\n1.2.3\nlinux-x64-portable\nNutriterm-1.2.3-Linux-x64\n"
                   f"{len(CONTENTS)}\n{DIGEST}\nevery-device\n").encode()
        message.write_bytes(payload)
        openssl("pkeyutl", "-verify", "-rawin", "-pubin", "-inkey", self.pub,
                "-in", message, "-sigfile", signature)
        self.output.unlink()
        self.cli("--sign", sync="maybe", ok=False)
        self.assertFalse(self.output.exists())

    def test_other_packages(self):
        signatures = set()
        for product, target, filename in [
            ("desktop", "linux-x64-deb", "nutriterm-desktop_1.2.3_amd64.deb"),
            ("desktop", "linux-x64-rpm", "nutriterm-desktop-1.2.3-1.x86_64.rpm"),
            ("desktop", "macos-arm64", "Nutriterm-1.2.3-macOS-arm64.zip"),
            ("desktop", "windows-x64", "Nutriterm-1.2.3-Windows-x64-Setup.exe"),
            ("terminal", "linux-x64", "nutriterm-1.2.3-x86_64-unknown-linux-gnu.tar.gz"),
            ("terminal", "macos-arm64", "nutriterm-1.2.3-aarch64-apple-darwin.tar.gz"),
            ("server", "linux-x64", "nutriterm-server-1.2.3-x86_64-unknown-linux-gnu.tar.gz"),
        ]:
            with self.subTest(product=product, target=target):
                package = self.root / filename
                package.write_bytes(CONTENTS)
                self.cli(product=product, target=target, artifact=package)
                self.cli("--sign", product=product, target=target, artifact=package)
                output = self.root / f"nutriterm-{product}-{target}.update.json"
                data = json.loads(output.read_bytes())
                self.assertEqual((data["target"], data["artifact"]), (target, filename))
                signatures.add(data["signature"])
                other = "terminal" if product == "desktop" else "desktop"
                self.cli(product=other, target=target, artifact=package, ok=False)
        self.assertEqual(len(signatures), 7)

    def test_requires_stable_version(self):
        for version in ("v1.2.3", "1.2", "1.2.3-rc.1", "1.2.3+build", "01.2.3", "1.02.3", "1.2.03",
                        "1.2.3\n", "1.２.3", "18446744073709551616.2.3"):
            with self.subTest(version=version):
                package = self.root / f"Nutriterm-{version}-Linux-x64"
                package.write_bytes(CONTENTS)
                self.cli(artifact=package, version=version, ok=False)
        self.assertFalse(self.output.exists())

    def test_requires_approved_artifact_and_key(self):
        self.cli(target="windows-x64", ok=False)
        self.cli(target="invalid", ok=False)
        self.cli(version="1.2.4", ok=False)
        self.cli(digest="0" * 64, ok=False)
        self.cli(digest=DIGEST.upper(), ok=False)
        self.cli(pin="", ok=False)
        self.cli(pin="0" * 64, ok=False)
        self.cli("--sign", pin="0" * 64, ok=False)
        other = self.root / "other.pem"
        openssl("genpkey", "-algorithm", "X25519", "-out", other)
        raw = openssl("pkey", "-in", other, "-pubout", "-outform", "DER")[-32:]
        self.cli(key=other, pin=raw.hex(), ok=False)
        self.cli()
        self.artifact.write_bytes(b"changed")
        self.cli("--sign", ok=False)
        self.assertFalse(self.output.exists())

    def test_invalid_sizes_and_links(self):
        self.artifact.write_bytes(b"")
        self.cli(digest=hashlib.sha256(b"").hexdigest(), ok=False)
        with self.artifact.open("r+b") as stream:
            stream.truncate(256 * 1024 * 1024 + 1)
        self.assertIn(b"256 MiB", self.cli(ok=False).stderr)
        self.artifact.unlink()
        self.cli(ok=False)
        other = self.root / "other"
        other.write_bytes(CONTENTS)
        self.artifact.symlink_to(other)
        self.cli(ok=False)
        self.assertFalse(self.output.exists())
        self.artifact.unlink()
        self.artifact.write_bytes(CONTENTS)
        missing = self.root / "missing"
        self.output.symlink_to(missing)
        self.cli(ok=False)
        self.cli("--sign", ok=False)
        self.assertTrue(self.output.is_symlink())
        self.assertFalse(missing.exists())


if __name__ == "__main__":
    unittest.main()
