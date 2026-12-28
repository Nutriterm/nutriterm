"""Quit the real app while something is being typed, as logging out does.

    dbus-run-session -- xvfb-run -a python3 -B desktop/tests/native/linux/quit.py EXECUTABLE

Uses a new diary in a temporary folder and needs WebKitWebDriver.
"""
from contextlib import closing
import json
import os
from pathlib import Path
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
from time import monotonic, sleep
import urllib.error
import urllib.request

WEIGHT = 'input[aria-label="Weight in kilograms"]'


def wait_for(read, message, seconds=30):
    deadline = monotonic() + seconds
    while monotonic() < deadline:
        value = read()
        if value:
            return value
        sleep(.1)
    raise AssertionError(message)


def running(folder):
    """The app's process, found by its own temporary folder."""
    for process in Path("/proc").glob("[0-9]*"):
        try:
            if os.fsencode(folder) in (process / "cmdline").read_bytes().split(b"\0"):
                return int(process.name)
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            continue
    return None


def quit_while_typing(binary, text):
    """What a new diary holds after SIGTERM, and how long that took."""
    # WebKit's own processes can still be writing here as they end.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as home:
        folder = str(Path(home, "diary"))
        with socket.create_server(("127.0.0.1", 0)) as free:
            port = free.getsockname()[1]
        env = dict(os.environ, HOME=home, XDG_CONFIG_HOME=home + "/config", XDG_DATA_HOME=home + "/data",
                   XDG_CACHE_HOME=home + "/cache", TAURI_AUTOMATION="true", TAURI_WEBVIEW_AUTOMATION="true",
                   LIBGL_ALWAYS_SOFTWARE="1", WEBKIT_DISABLE_DMABUF_RENDERER="1")
        env.pop("WAYLAND_DISPLAY", None)
        driver = subprocess.Popen(["WebKitWebDriver", f"--port={port}"], env=env)

        def ask(path, body):
            request = urllib.request.Request(f"http://127.0.0.1:{port}{path}", json.dumps(body).encode(),
                                             {"Content-Type": "application/json"})
            try:
                with urllib.request.urlopen(request, timeout=90) as reply:
                    return json.load(reply)["value"]
            except urllib.error.HTTPError as error:
                if error.code == 404:  # Not there yet.
                    return None
                raise AssertionError(error.read().decode()) from error

        def listening():
            with socket.socket() as probe:
                return probe.connect_ex(("127.0.0.1", port)) == 0

        try:
            wait_for(listening, "WebKitWebDriver didn't start")
            options = {"binary": str(binary), "args": ["--data-dir", folder]}
            session = "/session/" + ask("/session", {"capabilities": {"alwaysMatch": {
                "webkitgtk:browserOptions": options}}})["sessionId"]

            def element(selector):
                found = wait_for(lambda: ask(session + "/element", {"using": "css selector", "value": selector}),
                                 f"{selector} didn't appear", 60)
                return f"{session}/element/{next(iter(found.values()))}"

            ask(element("#standalone") + "/click", {})  # A new diary asks this first.
            field = element(WEIGHT)
            ask(field + "/click", {})
            if text:
                ask(field + "/value", {"text": text})
            sleep(.5)
            process = running(folder)
            assert process, "The app isn't running"
            started = monotonic()
            os.kill(process, signal.SIGTERM)
            wait_for(lambda: running(folder) is None, "The app is still running", 15)
            took = monotonic() - started
        finally:
            driver.terminate()
            driver.wait(timeout=10)
        # Someone may copy just this file.
        assert not Path(folder, "diary.sqlite3-wal").exists(), f"{text!r}: the diary wasn't closed"
        with closing(sqlite3.connect(f"file:{folder}/diary.sqlite3?mode=ro", uri=True)) as db:
            assert db.execute("PRAGMA quick_check").fetchone() == ("ok",)
            return [weight for weight, in db.execute("SELECT weight FROM weight_log")], took


def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    for text, expected, limit in [
        ("71.5", [71.5], 5),
        ("", [], 3),
        ("71..5", [], 12),  # It can't be saved, and nobody is there to ask.
    ]:
        saved, took = quit_while_typing(binary, text)
        assert saved == expected, f"{text!r}: the diary has {saved} instead of {expected}"
        assert took < limit, f"{text!r}: quitting took {took:.1f} s"
        print(f"{text!r}: saved {saved}, quit in {took:.1f} s")


if __name__ == "__main__":
    main()
