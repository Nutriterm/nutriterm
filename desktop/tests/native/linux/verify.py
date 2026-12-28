"""Exercise Linux packages on an isolated Xvfb display using a synthetic diary."""
import argparse
from contextlib import closing
import ctypes as c
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import tempfile
from time import monotonic, sleep

# They ship fewer notices and don't know --upgrade-diary.
BEFORE_RC3 = b"Nutriterm 0.2.0", b"Nutriterm 1.0.0-rc.1", b"Nutriterm 1.0.0-rc.2"


def extract_rpm(package, target):
    # Inspect and extract only the needed binary from our own Tauri RPM.
    lib = c.CDLL("libarchive.so.13")
    lib.archive_read_new.restype = c.c_void_p
    archive = c.c_void_p(lib.archive_read_new())
    assert archive
    lib.archive_entry_pathname.restype = c.c_char_p
    entry = c.c_void_p()
    try:
        lib.archive_read_support_filter_all(archive)
        lib.archive_read_support_format_all(archive)
        assert lib.archive_read_open_filename(archive, os.fsencode(package), 10240) == 0
        found = set()
        while True:
            status = lib.archive_read_next_header(archive, c.byref(entry))
            if status == 1:
                break
            assert status == 0
            name = lib.archive_entry_pathname(entry).decode().lstrip("./")
            if name == "usr/bin/nutriterm-desktop":
                with target.open("xb") as binary:
                    assert lib.archive_read_data_into_fd(archive, binary.fileno()) == 0
                target.chmod(0o700)
            if "/licenses/" in name:
                found.add(Path(name).name)
        assert target.is_file()
        return found
    finally:
        lib.archive_read_free(archive)


def diary_rows(path):
    with closing(sqlite3.connect(f"file:{path}?mode=ro", uri=True)) as db:
        assert db.execute("pragma quick_check").fetchone() == ("ok",)
        return db.execute("""
            select id, date, meal, food_id, serving_qty, serving_unit,
                   gram_weight, created_at, sort_order, deleted_at
              from diary_entries order by id
        """).fetchall()


def version(path, *, timeout=5.0):
    with closing(sqlite3.connect(f"file:{path}?mode=ro", uri=True, timeout=timeout)) as db:
        return db.execute("select version from schema_version").fetchone()[0]


def migration_complete(path):
    # The journal mode change may take an exclusive SQLite lock at startup.
    # Only this live probe may retry, and only until the existing launch deadline.
    try:
        return version(path, timeout=0.1) == 2
    except sqlite3.OperationalError as exc:
        if getattr(exc, "sqlite_errorcode", 0) & 255 not in (sqlite3.SQLITE_BUSY, sqlite3.SQLITE_LOCKED):
            raise
        return False


def extract(package, root, *, previous=False):
    root.mkdir()
    if package.suffix == ".deb":
        subprocess.run(["dpkg-deb", "-x", package, root / "unpacked"], check=True)
        binary = root / "unpacked/usr/bin/nutriterm-desktop"
        found = {p.name for p in (root / "unpacked/usr").glob("**/licenses/*") if p.is_file()}
    else:
        binary = root / "nutriterm-desktop"
        found = extract_rpm(package, binary)
    identity = subprocess.check_output([binary, "--version"]).strip()
    assert identity.startswith(b"Nutriterm ")
    required = {"NOTICE", "LICENSE"}
    # Never exempt the candidate.
    if not previous or identity not in BEFORE_RC3:
        required.update({"LICENSE-APACHE", "THIRD_PARTY_LICENSES.txt",
                         "RUST-COPYRIGHT.html", "RENDERER-LICENSES.txt"})
    assert required <= found, required - found
    return binary


def run(root, package, seed, previous):
    assert os.environ.get("NUTRITERM_TEST_MACHINE") == "1", "Run on a machine without your diary"
    home = root / "home"
    diary = home / ".local/share/nutriterm"
    shutil.copytree(seed, diary)
    data = diary / "diary.sqlite3"
    before = diary_rows(data)
    old_version = version(data)
    assert before and old_version == 1
    binary = extract(package, root / "candidate")
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(home / ".config"),
               XDG_DATA_HOME=str(home / ".local/share"), XDG_CACHE_HOME=str(home / ".cache"),
               LIBGL_ALWAYS_SOFTWARE="1", WEBKIT_DISABLE_DMABUF_RENDERER="1")
    env.pop("NUTRITERM_DATA_DIR", None)
    env.pop("WAYLAND_DISPLAY", None)
    x = c.CDLL("libX11.so.6")
    x.XOpenDisplay.restype = c.c_void_p
    display = c.c_void_p(x.XOpenDisplay(None))
    assert display
    screen = x.XDefaultRootWindow(display)

    def windows():
        children = c.POINTER(c.c_ulong)()
        count = c.c_uint()
        x.XQueryTree(display, screen, c.byref(c.c_ulong()), c.byref(c.c_ulong()),
                     c.byref(children), c.byref(count))
        results = []
        for i in range(count.value):
            name = c.c_char_p()
            if x.XFetchName(display, children[i], c.byref(name)):
                if name.value == b"Nutriterm":
                    results.append(children[i])
                x.XFree(name)
        if children:
            x.XFree(children)
        return results

    def has_diary_open(pid):
        for descriptor in Path("/proc", str(pid), "fd").iterdir():
            try:
                if descriptor.readlink() == data:
                    return True
            except FileNotFoundError:
                # The process closed a transient file after listing its FDs.
                continue
        return False

    def launch(executable, *, explicit=False):
        args = [executable]
        if explicit:
            args.extend(["--data-dir", str(diary)])
            if executable == binary or subprocess.check_output([executable, "--version"]).strip() not in BEFORE_RC3:
                args.append("--upgrade-diary")
        process = subprocess.Popen(args, env=env)
        # A busy disk can hold an upgrade's writes for half a minute.
        deadline = monotonic() + 120
        while monotonic() < deadline and process.poll() is None:
            found = windows()
            if len(found) == 1 and has_diary_open(process.pid):
                # An open file descriptor can precede WAL setup and the
                # migration commit. Let the older binary finish both.
                if migration_complete(data):
                    return process, found[0]
            sleep(.12)
        raise RuntimeError("No visible app with a migrated default diary")

    class CloseEvent(c.Structure):
        _fields_ = [("type", c.c_int), ("serial", c.c_ulong), ("send", c.c_int),
                    ("display", c.c_void_p), ("window", c.c_ulong), ("kind", c.c_ulong),
                    ("format", c.c_int), ("data", c.c_long * 5), ("padding", c.c_long * 24)]

    def close(process, window):
        event = CloseEvent(33, 0, 1, display, window, x.XInternAtom(display, b"WM_PROTOCOLS", 0), 32)
        event.data[0] = x.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
        assert x.XSendEvent(display, window, 0, 0, c.byref(event))
        x.XFlush(display)
        assert process.wait(timeout=15) == 0
        assert not windows()

    if previous:
        old_package, = previous.glob("*" + package.suffix)
        old_binary = extract(old_package, root / "previous", previous=True)
        # RC1 also requires confirmation when migrating an implicit diary.
        # Migrate only the synthetic data explicitly, then reopen it normally.
        process, window = launch(old_binary, explicit=True)
        close(process, window)
        process, window = launch(old_binary)
        close(process, window)
        assert diary_rows(data) == before
        print("Migrated with", old_package.name, "before launching", package.name)
    else:
        # Only an explicitly supplied private directory can be upgraded
        # unattended. Then verify the normal launcher reopens it.
        process, window = launch(binary, explicit=True)
        close(process, window)
        assert diary_rows(data) == before
    process, window = launch(binary)
    x.XSetInputFocus(display, screen, 1, 0)
    x.XSync(display, 0)
    assert subprocess.run([binary], env=env, timeout=15).returncode == 0
    sleep(.5)
    focused = c.c_ulong()
    x.XGetInputFocus(display, c.byref(focused), c.byref(c.c_int()))
    assert focused.value == window and windows() == [window] and process.poll() is None
    close(process, window)
    process, window = launch(binary)
    close(process, window)
    assert diary_rows(data) == before
    assert version(data) == 2
    x.XCloseDisplay(display)
    print(package.name, f"schema {old_version} → 2, launch, second-instance focus, restart, integrity and amounts passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("seed", type=Path)
    parser.add_argument("packages", type=Path, nargs="+")
    parser.add_argument("--upgrade-from", type=Path)
    args = parser.parse_args()
    paths = [None, args.upgrade_from] if args.upgrade_from else [None]
    for previous in paths:
        for file in args.packages:
            # WebKit's own processes can still be writing here as they end.
            with tempfile.TemporaryDirectory(dir=".", ignore_cleanup_errors=True) as stage:
                run(Path(stage).resolve(), file.resolve(), args.seed.resolve(), previous)
