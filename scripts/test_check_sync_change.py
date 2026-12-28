"""Compare edited copies of the real sources with a release in a throwaway repository."""

from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest import mock

import check_sync_change as check


class SyncChange(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for path in (check.FORMAT, *check.FOODS, *check.READERS):
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(check.ROOT / path, self.root / path)
        for args in (["init", "-q"], ["add", "."],
                     ["-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                      "commit", "-q", "-m", "Release"], ["tag", "v1.0.0"]):
            subprocess.run(["git", *args], cwd=self.root, check=True)
        patched = mock.patch.object(check, "ROOT", self.root)
        patched.start()
        self.addCleanup(patched.stop)

    def test_an_unchanged_release(self):
        self.assertEqual(check.changes("v1.0.0"), ([], []))

    def test_a_new_record_format(self):
        path = self.root / check.FORMAT
        now = check.record_format(path.read_bytes())
        self.assertGreaterEqual(now, 2)
        path.write_text(path.read_text().replace(
            f"const SCHEMA: u32 = {now};", f"const SCHEMA: u32 = {now + 1};"))
        reasons, review = check.changes("v1.0.0")
        self.assertEqual((len(reasons), review), (1, []))
        self.assertIn(f"from {now} to {now + 1}", reasons[0])

    def test_changed_foods_and_readers(self):
        for path in (*check.FOODS, *check.READERS):
            with self.subTest(path=path):
                original = (self.root / path).read_bytes()
                (self.root / path).write_bytes(original + b" ")
                reasons, review = check.changes("v1.0.0")
                (self.root / path).write_bytes(original)
                self.assertEqual(len(reasons), path in check.FOODS)
                self.assertEqual(review, [path] if path in check.READERS else [])

    def test_releases_before_formats_were_stated(self):
        self.assertEqual(check.record_format(None), 1)
        self.assertEqual(check.record_format(b"no format here"), 1)


if __name__ == "__main__":
    unittest.main()
