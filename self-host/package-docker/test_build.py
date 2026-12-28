"""Check the kit without Docker, using tiny made-up images."""

import hashlib
import io
import json
from pathlib import Path
import runpy
import tarfile
import tempfile
import types
import unittest

HERE = Path(__file__).resolve().parent
build = types.SimpleNamespace(**runpy.run_path(str(HERE / "build.py")))
VERSION = build.version()


def sha(data):
    return "sha256:" + hashlib.sha256(data).hexdigest()


class Kit(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        for name in build.IMAGES:
            for arch in ("amd64", "arm64"):
                self.image(name, arch)

    def image(self, name, arch, version=VERSION, damage=False, file=None):
        layer = f"{name} {arch}".encode()
        config = json.dumps({"architecture": arch, "os": "linux",
                             "config": {"Labels": build.labels(name, version)}}).encode()
        manifest = json.dumps({"config": {"digest": sha(config)}, "layers": [{"digest": sha(layer)}]}).encode()
        top = json.dumps({"manifests": [{"mediaType": build.MANIFEST, "digest": sha(manifest)}]}).encode()
        with tarfile.open(self.folder / f"nutriterm-{name}-{VERSION}-{file or arch}.tar", "w") as tar:
            build.add(tar, "index.json", top)
            for data in (config, manifest, layer):
                build.add(tar, "blobs/" + sha(data).replace(":", "/"), data + b"x" * damage)

    def kit(self, registry="registry.invalid/nutriterm"):
        build.kit(types.SimpleNamespace(folder=self.folder, registry=registry))
        with tarfile.open(self.folder / f"nutriterm-docker-{VERSION}.tar.gz") as tar:
            return {m.name.partition("/")[2]: tar.extractfile(m).read().decode() for m in tar}

    def test_the_kit_names_the_exact_images_and_holds_no_build(self):
        files = self.kit()
        for path, service in {"compose.yaml": "sync", "compose.web.yaml": "web"}.items():
            with tarfile.open(self.folder / f"nutriterm-{service}-{VERSION}.oci.tar") as tar:
                top = json.load(tar.extractfile("index.json"))["manifests"][0]
                index = tar.extractfile("blobs/" + top["digest"].replace(":", "/")).read()
                held = {"sha256:" + Path(m.name).name for m in tar if m.name.startswith("blobs/")}
            self.assertEqual(sha(index), top["digest"])
            entries = json.loads(index)["manifests"]
            self.assertEqual([e["platform"]["architecture"] for e in entries], ["amd64", "arm64"])
            self.assertLessEqual({e["digest"] for e in entries}, held)
            self.assertIn(f"    image: registry.invalid/nutriterm/nutriterm-{service}:{VERSION}@{top['digest']}\n",
                          files[path])
            self.assertNotIn("build:", files[path])
        self.assertNotIn("Dockerfile", files)
        self.assertNotIn("@VERSION@", files["README.md"])
        self.assertEqual(set(files), {"README.md", ".env", "compose.yaml", "compose.web.yaml", "transfer.sh",
                                      "LICENSE", "LICENSE-APACHE", "NOTICE"})

    def test_a_damaged_image_is_refused(self):
        self.image("web", "arm64", damage=True)
        with self.assertRaisesRegex(ValueError, "damaged"):
            self.kit()

    def test_an_image_from_another_version_is_refused(self):
        self.image("sync", "amd64", version="0.0.1")
        with self.assertRaisesRegex(ValueError, "not built from this version"):
            self.kit()

    def test_two_images_for_one_processor_are_refused(self):
        self.image("web", "amd64", file="other64")
        with self.assertRaisesRegex(ValueError, "each processor"):
            self.kit()


if __name__ == "__main__":
    unittest.main()
