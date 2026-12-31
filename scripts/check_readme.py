#!/usr/bin/env python3
"""Check the commands and file names in README.md.

    python3 -B scripts/check_readme.py [RELEASE-FOLDER]
    python3 -B scripts/check_readme.py run NAME...

The first needs nothing installed. The second pastes those commands into one new
terminal, exactly as printed. They install things, so use a throwaway account.
"""

from pathlib import Path
import os
import re
import shlex
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
README = (ROOT / "README.md").read_text(encoding="utf-8")
# Every command by its place in README.md. A new one fails until it has a name
# here and a test that runs it.
COMMANDS = {
    "Get Started": ["terminal"],
    "Install From A Release": ["desktop", "server", "docker", "brew-terminal", "brew-desktop", "cargo", "winget", "scoop"],
    "Build From Source": ["clone"],
    "Terminal And CLI": ["build-terminal", "trial"],
    "Desktop": ["build-desktop"],
    "Web": ["build-web"],
    "Self-Hosting": ["build-sync", "build-server"],
    "Android": ["build-android"],
    "iPhone": ["build-iphone"],
    "Scripts And Agents": ["scripts"],
    "Run The Checks And Build An Archive": ["checks"],
}
INSTALLS = ["terminal", "desktop", "server", "docker"]
# These open the app. Each screen it shows a new diary, and the key to press there.
APPS = ["build-terminal", "trial"]
SCREENS = [("\x1b[?1049h", ""), ("Continue", "\r"), ("acknowledge", "\r"), ("help", "q"), ("\x1b[?1049l", "")]


def commands():
    """The printed commands by name. Blank lines separate the ones that share a block."""
    found, section, block = {}, "", None
    for line in README.splitlines():
        if block is not None:
            if line.strip() != "```":
                block.append(line)
                continue
            found.setdefault(section, []).extend("\n".join(block).strip().split("\n\n"))
            block = None
        elif re.match(r"\s*(```|~~~)", line):
            if line not in ("```sh", "```powershell"):
                raise SystemExit(f"README.md has a block under {section} that isn't marked sh or powershell")
            block = []
        elif title := re.match(r"## (.+)|<summary><strong>(.+?)</strong>", line):
            section = title[1] or title[2]
    counts = {section: len(names) for section, names in COMMANDS.items()}
    if {section: len(texts) for section, texts in found.items()} != counts:
        raise SystemExit("\n".join(
            ["The commands in README.md and scripts/check_readme.py differ. Give each one a name and a test."]
            + [f"{section} has {len(found.get(section, []))}, not {counts.get(section, 0)}"
               for section in {**found, **counts} if len(found.get(section, [])) != counts.get(section, 0)]))
    return {name: text for section, names in COMMANDS.items() for name, text in zip(names, found[section])}


def check(release=None):
    import tomllib  # Running a command works with the older Python on a Mac.
    from sign_update import ARTIFACTS

    errors, printed = [], commands()
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    script = (ROOT / "install.sh").read_text(encoding="utf-8")
    releases = re.search(r"^RELEASES=(\S+)$", script, re.M)[1]

    for name in INSTALLS:
        words = shlex.split(printed[name], comments=True)
        options = [word for word in words if re.match("--.", word)]
        if options != ([] if name == "terminal" else ["--" + name]):
            errors.append(f"The {name} command has {' '.join(options) or 'no option'}")
        if f"{releases}/latest/download/install.sh" not in words:
            errors.append(f"The {name} command has another address than install.sh")
        if subprocess.run(["sh", ROOT / "install.sh", *options, "--help"], capture_output=True).returncode:
            errors.append(f"install.sh doesn't have {' '.join(options)}")

    table = dict(re.findall(r"\| \[`([^`]+)`\]\((\S+)\) \|$", README, re.M))
    errors += [f"{file} links to {link}" for file, link in table.items()
               if link != f"{releases}/download/v{version}/{file}"]
    # The files that update themselves, and the ones the installer looks for.
    files = {name.format(version) for names in ARTIFACTS.values() for name in names.values()}
    files |= {start + version + end for start, end in re.findall(r"find_release (\S+) ([^\s\"$]+)$", script, re.M)}
    if release:
        files = {line.split()[1] for line in (Path(release) / "SHA256SUMS").read_text().splitlines()}
        errors += [f"The release doesn't have {file}" for file in sorted(table.keys() - files)]
    errors += [f"The table in README.md doesn't have {file}" for file in sorted(files - table.keys())
               if file != "install.sh" and "-licenses" not in file]
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"{len(printed)} commands and {len(table)} files in README.md checked")


def paste(names):
    """Exit with the status of the first command that fails."""
    import fcntl
    import pty
    import select
    import struct
    import termios
    from check_terminal import claim_terminal

    printed = commands()
    terminal, inside = pty.openpty()
    fcntl.ioctl(inside, termios.TIOCSWINSZ, struct.pack("HHHH", 48, 160, 0, 0))
    program = os.environ.get("SHELL", "/bin/bash")
    # Terminal on a Mac opens a login shell.
    shell = subprocess.Popen([program, "-il" if sys.platform == "darwin" else "-i"],
                             stdin=inside, stdout=inside, stderr=inside, preexec_fn=claim_terminal)
    os.close(inside)
    seen = ""

    def read(seconds):
        """What it shows next. None if it's quiet that long, empty once the shell is gone."""
        nonlocal seen
        if not select.select([terminal], [], [], seconds)[0]:
            return None
        try:
            data = os.read(terminal, 65536)
        except OSError:  # Linux says this when the shell is gone.
            data = b""
        sys.stdout.buffer.write(data)
        sys.stdout.flush()
        seen += data.decode(errors="replace")
        return data

    def expect(marker, seconds=3600):
        nonlocal seen
        while marker not in seen:
            data = read(seconds)
            if data is None:
                raise SystemExit(f"\nIt never showed {marker!r}")
            if not data:
                return False
        seen = seen.partition(marker)[2]
        return True

    def press(keys):
        os.write(terminal, keys.replace("\n", "\r").encode())

    def command(text):
        # Wait for the prompt. Gradle takes what is typed while it runs.
        deadline = time.monotonic() + 3600
        while (data := read(1)) or data is None and os.tcgetpgrp(terminal) != shell.pid:
            if time.monotonic() > deadline:
                raise SystemExit("\nThe command never ended")
        if data is None:
            press(text + "\n")

    expect("% " if program.endswith("zsh") else "$ ", 60)
    for name in names:
        text = printed.get(name, name)  # Anything else is typed as it is.
        print(f"\n== {name}\n{text}\n", flush=True)
        command("set -e\n" + text)
        for screen, key in SCREENS if name in APPS else []:
            if not expect(screen):
                break
            press(key)
        command("[ $? = 0 ] || exit 1")
    command("exit")
    expect("\0")  # Nothing prints this, so it reads to the end.
    raise SystemExit(shell.wait())


if __name__ == "__main__":
    if sys.argv[1:2] == ["run"]:
        paste(sys.argv[2:])
    else:
        check(*sys.argv[1:])
