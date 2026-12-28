#!/usr/bin/env python3
"""Check a trusted Unix build with a new diary and a real pseudo-terminal."""

import argparse
import fcntl
import os
from pathlib import Path
import pty
import select
import signal
import struct
import subprocess
import tempfile
import termios
import time


def wait_for(fd, marker):
    deadline = time.monotonic() + 30
    screen = bytearray()
    while marker not in screen:
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not select.select([fd], [], [], remaining)[0]:
            raise TimeoutError(f"screen never showed {marker!r}")
        data = os.read(fd, 65536)
        if not data:
            raise EOFError(f"terminal closed before {marker!r}")
        screen.extend(data)
    return screen


def claim_terminal():
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


def exercise(cmd, env, mode):
    master, slave = pty.openpty()
    try:
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 48, 160, 0, 0))
        proc = subprocess.Popen(cmd, env=env, stdin=slave, stdout=slave, stderr=slave,
                                preexec_fn=claim_terminal if mode != "detached" else None)
    finally:
        os.close(slave)
    try:
        if mode in ("quit", "palette"):
            if mode == "quit":
                wait_for(master, b"Continue")
                os.write(master, b"\r")
                wait_for(master, b"acknowledge")
                os.write(master, b"\r")
            screen = wait_for(master, b"help")
            if mode == "quit" and b"catppuccin" not in screen:
                raise RuntimeError("expected Catppuccin on first launch")
            if mode == "palette":
                if b"terminal" not in screen or b"38;2;" in screen or b"48;2;" in screen:
                    raise RuntimeError("expected a terminal palette with no RGB escapes")
            os.write(master, b"q")
            # Drain the final screen so writing it cannot block exit.
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline:
                if not select.select([master], [], [], max(0, deadline - time.monotonic()))[0]:
                    break
                try:
                    if not os.read(master, 65536):
                        break
                except OSError:
                    break
        else:
            wait_for(master, b"Oat milk")
            # Wait until the first frame is written and the idle reader is waiting.
            deadline = time.monotonic() + 5
            while select.select([master], [], [], 0.15)[0]:
                if time.monotonic() > deadline:
                    raise TimeoutError("terminal did not become idle")
                if not os.read(master, 65536):
                    raise EOFError("terminal closed early")
            os.close(master)
            master = None

        result = proc.wait(timeout=4)
        allowed = {0} if mode in ("quit", "palette") else {0, 1, -signal.SIGHUP}
        if result not in allowed:
            raise RuntimeError(f"{mode} returned {result}")
        print(f"{mode} exited promptly ({result})")
    finally:
        if proc.poll() is None:
            proc.send_signal(signal.SIGINT)
            proc.wait(timeout=5)
        if master is not None:
            os.close(master)


def check(executable):
    with tempfile.TemporaryDirectory() as tmp:
        env = dict(os.environ, HOME=tmp, TERM="xterm-256color",
                   XDG_CONFIG_HOME=tmp, XDG_DATA_HOME=tmp, NUTRITERM_DATA_DIR=tmp)
        cmd = [executable.resolve(), "--config", Path(tmp) / "test.toml"]
        subprocess.run(cmd + ["log", "--id", "175334", "--grams", "100"],
                       env=env, check=True)
        for mode in ("quit", "hangup", "detached"):
            exercise(cmd, env, mode)
        exercise(cmd + ["--theme", "terminal"], env, "palette")
        result = subprocess.check_output(cmd + ["list"], env=env)
        if b"Oat milk" not in result:
            raise RuntimeError("lost the test entry after disconnect")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    check(parser.parse_args().executable)
