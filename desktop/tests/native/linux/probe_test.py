"""Exercise the Linux harness during and after a SQLite startup lock."""
from contextlib import closing
from pathlib import Path
import sqlite3
import tempfile
import unittest

from verify import migration_complete


class MigrationProbeTest(unittest.TestCase):
    def test_busy_is_transient_but_only_version_two_is_ready(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / 'diary.sqlite3'
            with closing(sqlite3.connect(path)) as writer:
                writer.executescript("CREATE TABLE schema_version(version INTEGER);"
                                     "INSERT INTO schema_version VALUES (1);")
                self.assertFalse(migration_complete(path))
                writer.execute("BEGIN EXCLUSIVE")
                writer.execute("UPDATE schema_version SET version=2 WHERE version=1")
                self.assertFalse(migration_complete(path))
                writer.commit()
                self.assertTrue(migration_complete(path))

    def test_missing_schema_surfaces_immediately(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / 'diary.sqlite3'
            path.touch()
            with self.assertRaisesRegex(sqlite3.OperationalError, "no such table"):
                migration_complete(path)


if __name__ == "__main__":
    unittest.main()
