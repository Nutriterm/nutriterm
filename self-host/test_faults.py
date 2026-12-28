"""Break the finished sync server while it writes, and check what is left.

usage: python3 test_faults.py BINARY [CASE...]    (Linux with bubblewrap)

The Go tests cover the same rules from inside. This one fills a real disk and
kills a real server.
"""

import contextlib
import http.client
import json
import os
import pathlib
import random
import resource
import socket
import subprocess
import sys
import tempfile
import time

DISK = 300_000
NOTE = "note/2026-03-04"


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Server:
    def __init__(self, data):
        self.data, self.port, self.proc = pathlib.Path(data), free_port(), None
        self.log = self.data.parent / "server.log"
        self.env = {
            **os.environ,
            "NUTRITERM_SYNC_DATA": str(data),
            "NUTRITERM_SYNC_LISTEN": f"127.0.0.1:{self.port}",
        }

    def run(self, *args, **options):
        done = subprocess.run([binary, *args], env=self.env, capture_output=True, text=True, timeout=30, **options)
        return done.returncode, done.stderr.strip()

    def start(self, largest_file=None):
        def before():
            if largest_file:
                resource.setrlimit(resource.RLIMIT_FSIZE, (largest_file, largest_file))

        with self.log.open("a") as log:
            self.proc = subprocess.Popen([binary, "serve"], env=self.env, preexec_fn=before, stderr=log)
        for _ in range(1000):
            with socket.socket() as s:
                if s.connect_ex(("127.0.0.1", self.port)) == 0:
                    return
            assert self.proc.poll() is None, f"the server ended: {self.log.read_text()}"
            time.sleep(0.01)
        raise AssertionError("the server did not start")

    def kill(self):
        self.proc.kill()
        self.proc.wait()

    def pair(self, name):
        file = self.data.parent / f"{name}.key"
        assert self.run("pair", name, str(file)) == (0, "")
        self.key = file.read_text().strip()

    def call(self, method, body=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=30)
        try:
            c.request(method, "/v1/diary", body, {"Authorization": f"Bearer {self.key}", "Nutriterm-History": "ids"})
            r = c.getresponse()
            return r.status, r.read()
        finally:
            c.close()

    def diary(self):
        status, body = self.call("GET")
        assert status == 200, status
        return json.loads(body)

    def upload(self, size, letter):
        """The next upload, with one note of this size."""
        old = self.diary()
        history = old.pop("history", [])
        new = {**old, "schema": 3, "next": f"{random.getrandbits(64):016x}", "records": {NOTE: {"note": letter * size}}}
        if history:
            new["parent"] = history[-1]
        return new

    def save(self, size, letter):
        return self.call("PUT", json.dumps(self.upload(size, letter)).encode())[0]

    def note(self):
        note = self.diary()["records"].get(NOTE, {}).get("note", "")
        return len(note), note[:1]

    def unfinished(self):
        return [p.name for p in self.data.iterdir() if p.name.startswith(".pending-")]


@contextlib.contextmanager
def server(folder=None):
    with contextlib.ExitStack() if folder else tempfile.TemporaryDirectory() as made:
        s = Server(pathlib.Path(folder or made) / "data")
        try:
            yield s
        finally:
            if s.proc:
                s.kill()


def a_save_that_breaks_off_changes_nothing():
    with server() as s:
        s.pair("laptop")
        s.start(largest_file=64 << 10)
        assert s.save(9000, "a") == 200
        assert s.save(200_000, "b") == 500
        assert (s.note(), s.unfinished()) == ((9000, "a"), [])
        s.kill()
        s.start()
        assert s.note() == (9000, "a")
        assert s.save(200_000, "c") == 200


def a_kill_leaves_one_whole_diary_and_no_files():
    seen = {"old": 0, "new": 0, "answered": 0, "cut off": 0}
    with server() as s:
        s.pair("laptop")
        s.start()
        assert s.save(2_000_000, "a") == 200
        began = time.monotonic()
        assert s.save(2_000_000, "z") == 200
        usual = time.monotonic() - began
        rng = random.Random(7)
        for n in range(200):
            old, upload = s.diary(), s.upload(2_000_000 + n, "bcdef"[n % 5])
            body = json.dumps(upload).encode()
            with socket.create_connection(("127.0.0.1", s.port), timeout=20) as c:
                head = f"PUT /v1/diary HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {s.key}\r\nContent-Length: {len(body)}\r\n\r\n"
                c.sendall(head.encode() + body)
                time.sleep(rng.random() * usual * 1.5)
                s.kill()
                try:
                    answered = c.recv(64).startswith(b"HTTP/1.1 200")
                except OSError:
                    answered = False
            seen["cut off"] += bool(s.unfinished())
            s.start()
            assert s.unfinished() == [], "an unfinished save stays for ever"
            now = s.diary()
            seen["answered"] += answered
            if now["revision"] == old["revision"]:
                assert now == old
                assert not answered, "the server said saved, then forgot"
                seen["old"] += 1
            else:
                assert now["revision"] == old["revision"] + 1
                assert now["records"] == upload["records"]
                assert now["history"] == [*old["history"], upload["next"]]
                seen["new"] += 1
            if n >= 24 and all(seen.values()):
                break
        assert all(seen.values()), f"the kills didn't land everywhere: {seen}"
    print(f"  {n + 1} kills: {seen}")


def nearly_full_disk(folder):
    with server(folder) as s:
        s.pair("laptop")
        s.start()
        assert s.save(160_000, "a") == 200
        assert s.save(200_000, "b") == 500
        assert (s.note(), s.unfinished()) == ((160_000, "a"), [])
        # What `sh transfer.sh backup-sync` runs, with a new name each time.
        for name in ("nutriterm-one.backup.json", "nutriterm-two.backup.json"):
            code, said = s.run("backup", str(s.data / name))
            assert code == 1, "this test needs a backup that doesn't fit"
            assert s.save(100_000, "c") == 200, "a failed backup stopped all syncing"
            assert not (s.data / name).exists(), "half a backup is left"
            assert said.endswith("No space left"), said
            assert s.save(160_000, "d") == 200
        assert "Could not save the diary: No space left" in s.log.read_text()
        assert s.save(1000, "e") == 200
        assert s.run("backup", str(s.data / "nutriterm-one.backup.json")) == (0, "")


def full_disk_at_the_first_start(folder):
    with server(folder) as s:
        s.data.mkdir(exist_ok=True)
        filler = s.data / "filler"
        with filler.open("wb", buffering=0) as f, contextlib.suppress(OSError):
            while True:
                f.write(bytes(4096))
        code, said = s.run("serve")
        assert code == 1, "this test needs a full disk"
        filler.unlink()
        s.pair("laptop")
        s.start()
        assert s.diary()["revision"] == 0
        assert said.endswith("No space left"), said
        assert s.save(1000, "a") == 200


def restore_without_room(folder):
    with server(folder) as s:
        source = {"diary_id": "3b1c4f2e-90ab-4cde-8f01-23456789abcd", "revision": 7, "schema": 2}
        for size, letter in ((400_000, "a"), (100_000, "b")):
            text = json.dumps({**source, "records": {NOTE: {"note": letter * size}}})
            code, said = s.run("restore", "-", input=text)
            if size > DISK:
                assert code == 1, "this test needs a restore that doesn't fit"
                assert not (s.data / "diary.json").exists(), "half a diary blocks the next try"
                assert s.unfinished() == []
                assert said.endswith("No space left"), said
        assert (code, said) == (0, "")
        s.pair("laptop")
        s.start()
        assert s.note() == (100_000, "b")


CASES = [a_save_that_breaks_off_changes_nothing, a_kill_leaves_one_whole_diary_and_no_files]
SMALL = [nearly_full_disk, full_disk_at_the_first_start, restore_without_room]


def on_a_small_disk(case):
    """Run the case again where the data folder is a disk of its own."""
    with tempfile.TemporaryDirectory() as folder:
        data = pathlib.Path(folder, "data")
        data.mkdir()
        subprocess.run(
            ["bwrap", "--bind", "/", "/", "--dev-bind", "/dev", "/dev", "--die-with-parent",
             "--perms", "0700", "--size", str(DISK), "--tmpfs", data,
             sys.executable, "-B", __file__, binary, "--on", folder, case.__name__],
            check=True)


binary, *wanted = sys.argv[1:]
binary = str(pathlib.Path(binary).resolve())
if wanted[:1] == ["--on"]:
    assert os.statvfs(pathlib.Path(wanted[1], "data")).f_blocks * 4096 < 2 * DISK, "this needs a small disk"
    globals()[wanted[2]](wanted[1])
    sys.exit()
unknown = set(wanted) - {case.__name__ for case in CASES + SMALL}
assert not unknown, f"no such case: {unknown}"
for case in CASES + SMALL:
    if not wanted or case.__name__ in wanted:
        print("==", case.__name__.replace("_", " "), flush=True)
        on_a_small_disk(case) if case in SMALL else case()
