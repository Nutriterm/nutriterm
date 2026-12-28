"""Cargo and rustc write UTF-8. Read it on computers that default to something else, as Windows does."""

import os
from pathlib import Path
import subprocess
import sys
import unittest

READ = r"""
import sys
import desktop_notices, package
show = (sys.executable, "-c", "import sys; sys.stdout.buffer.write('Lo\\u00efc \\u6771'.encode())")
for read in (desktop_notices.command, package.output):
    assert read(*show) == "Lo\u00efc \u6771", read
"""


class Output(unittest.TestCase):
    def test_authors_outside_the_local_encoding(self):
        env = {**os.environ, "LC_ALL": "C", "PYTHONCOERCECLOCALE": "0", "PYTHONUTF8": "0"}
        run = subprocess.run([sys.executable, "-B", "-c", READ], cwd=Path(__file__).parent,
                             env=env, capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stderr)


if __name__ == "__main__":
    unittest.main()
