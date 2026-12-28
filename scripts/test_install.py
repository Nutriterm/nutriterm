"""Run install.sh exactly as shipped against a stand-in for the release page.

The stand-in is a local proxy that answers as github.com with a throwaway
certificate. Only the test's own environment points there. The script has no
setting for it.

    python3 -B scripts/test_install.py                 The checks, with small fake programs
    python3 -B scripts/test_install.py serve FOLDER ENV   Serve real files until interrupted
"""

from contextlib import contextmanager
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import os
from pathlib import Path
import shutil
import ssl
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "install.sh"
RELEASES = "/Nutriterm/nutriterm/releases"
LINUX = "x86_64-unknown-linux-gnu"


def certificate(folder):
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes",
                    "-days", "2", "-subj", "/CN=github.com", "-addext", "subjectAltName=DNS:github.com",
                    "-keyout", folder / "key.pem", "-out", folder / "ca.pem"], check=True, capture_output=True)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(folder / "ca.pem", folder / "key.pem")
    return context


class Release(ThreadingHTTPServer):
    """github.com, reached with CONNECT the way any HTTPS proxy is."""
    daemon_threads = True

    def __init__(self, files, version, context, port=0):
        super().__init__(("127.0.0.1", port), Reply)
        self.files, self.version, self.context = files, version, context
        self.asked, self.cut, self.plain, self.shown = [], set(), False, False

    def handle_error(self, request, client_address):
        pass  # A client may hang up on purpose.


class Reply(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, line, *values):
        if self.server.shown:
            print(line % values, flush=True)

    def finish(self):
        super().finish()
        self.connection.close()

    def do_CONNECT(self):
        if self.path != "github.com:443":
            self.send_error(403)
            return
        self.send_response(200)
        self.end_headers()
        self.connection = self.server.context.wrap_socket(self.connection, server_side=True)
        self.rfile, self.wfile = self.connection.makefile("rb"), self.connection.makefile("wb", 0)
        self.close_connection = False

    def do_GET(self):
        server = self.server
        server.asked.append(self.path.removeprefix(RELEASES))
        latest = RELEASES + "/latest/download/"
        exact = f"{RELEASES}/download/v{server.version}/"
        if self.path.startswith(latest):  # GitHub answers this with the version's own address.
            self.send_response(302)
            scheme = "http" if server.plain else "https"
            self.send_header("Location", f"{scheme}://github.com{exact}{self.path[len(latest):]}")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        file = server.files / self.path.removeprefix(exact)
        if not self.path.startswith(exact) or "/" in self.path.removeprefix(exact) or not file.is_file():
            self.send_error(404)
            return
        data = file.read_bytes()
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data[:len(data) // 2] if file.name in server.cut else data)
        if file.name in server.cut:
            self.close_connection = True


@contextmanager
def serving(server):
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        yield server
    finally:
        server.shutdown()
        server.server_close()


def reach(server, ca):
    return {"https_proxy": f"http://127.0.0.1:{server.server_port}", "CURL_CA_BUNDLE": str(ca)}


def archive(path, files):
    """Write a .tar.gz with one folder named like it. Values are text, with a leading ! for a program."""
    with tarfile.open(path, "w:gz") as tar:
        for name, text in files.items():
            info = tarfile.TarInfo(f"{path.name.removesuffix('.tar.gz')}/{name}")
            data = text.removeprefix("!").encode()
            info.size, info.mode = len(data), 0o755 if text.startswith("!") else 0o644
            tar.addfile(info, io.BytesIO(data))


def program(name, version, more=""):
    return f'!#!/bin/sh\n[ "$1" != --version ] || {{ echo "{name} {version}"; exit; }}\n{more}'


NOTICES = {name: "notice" for name in (
    "LICENSE", "LICENSE-APACHE", "NOTICE", "CREDITS.md", "THIRD_PARTY_NOTICES.md",
    "THIRD_PARTY_LICENSES.txt", "RUST-COPYRIGHT.html")}


def publish(folder, version, terminal=None):
    """A release with small programs that only know their version."""
    folder.mkdir()
    archive(folder / f"nutriterm-{version}-{LINUX}.tar.gz",
            {"nutriterm": terminal or program("nutriterm", version), "README.md": "guide", **NOTICES})
    archive(folder / f"nutriterm-server-{version}-{LINUX}.tar.gz", {
        "nutriterm-web": program("nutriterm-web", version),
        "start": '!#!/bin/sh\n[ "$1" != backup ] || { [ ! -e "$HOME/full" ] && echo saved > "$HOME/backup.tar.gz"; }\n'})
    desktop = f"Nutriterm-{version}-Linux-x64"
    (folder / desktop).write_text(program("Nutriterm", version)[1:])
    archive(folder / f"{desktop}-licenses.tar.gz", {
        "nutriterm-desktop.desktop": "[Desktop Entry]\nExec=nutriterm-desktop\nIcon=nutriterm-desktop\n",
        "nutriterm-desktop.png": "icon", **NOTICES})
    archive(folder / f"nutriterm-docker-{version}.tar.gz",
            {"compose.yaml": "name: nutriterm", "transfer.sh": 'echo "transfer $*" >> "$DOCKER_LOG"\n'})
    # Other files a release holds, with names a loose match could take.
    for other in (f"nutriterm-{version}-source.tar.gz", f"nutriterm-mobile-{version}-source.tar.gz"):
        (folder / other).write_text(other)
    checksums(folder)


def checksums(folder):
    lines = [f"{hashlib.sha256(file.read_bytes()).hexdigest()}  {file.name}\n"
             for file in sorted(folder.iterdir()) if file.name != "SHA256SUMS"]
    (folder / "SHA256SUMS").write_text("".join(lines))


@unittest.skipUnless(sys.platform == "linux", "The fake programs are for Linux")
class Install(unittest.TestCase):
    shell = "sh"

    @classmethod
    def setUpClass(cls):
        cls.shared = tempfile.TemporaryDirectory(prefix="nutriterm install ")
        cls.addClassCleanup(cls.shared.cleanup)
        cls.root = Path(cls.shared.name)
        cls.context = certificate(cls.root)
        publish(cls.root / "1.0.0", "1.0.0")
        publish(cls.root / "1.0.1", "1.0.1")

    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="nutriterm home ")
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name, "me")
        self.tmp, self.stubs = Path(tmp.name, "tmp"), Path(tmp.name, "stubs")
        for folder in (self.home, self.tmp, self.stubs):
            folder.mkdir()
        self.diary = self.home / ".local/share/nutriterm/diary.sqlite3"
        self.diary.parent.mkdir(parents=True)
        self.diary.write_text("my diary")
        self.release("1.0.0")

    def release(self, version, edit=None):
        files = self.root / version
        if edit:
            files = self.tmp.parent / f"release {len(list(self.tmp.parent.iterdir()))}"
            shutil.copytree(self.root / version, files)
            edit(files)
        server = Release(files, version, self.context)
        started = serving(server)
        started.__enter__()
        self.addCleanup(started.__exit__, None, None, None)
        self.server = server
        return server

    def stub(self, name, body):
        file = self.stubs / name
        file.write_text("#!/bin/sh\n" + body)
        file.chmod(0o755)

    def run_script(self, *args, ok=True, script=None, **env):
        result = subprocess.run(
            [self.shell, "-s", "--", *args], input=SCRIPT.read_bytes() if script is None else script,
            capture_output=True, cwd=self.home, timeout=60,
            env={"HOME": str(self.home), "PATH": f"{self.stubs}:/usr/bin:/bin", "TMPDIR": str(self.tmp),
                 "SHELL": "/bin/bash", "LANG": "C.UTF-8", **reach(self.server, self.root / "ca.pem"), **env})
        output = (result.stdout + result.stderr).decode()
        self.assertEqual(result.returncode == 0, ok, output)
        self.assertEqual(self.diary.read_text(), "my diary")
        self.assertEqual(list(self.tmp.iterdir()), [], "It wrote outside the home folder")
        self.assertEqual(list(self.home.rglob(".nutriterm-install*")), [], "It left its working folder")
        return output

    def files(self):
        return {str(file.relative_to(self.home)): file.read_bytes()
                for file in self.home.rglob("*") if file.is_file()}

    def version(self, path=".local/bin/nutriterm"):
        return subprocess.check_output([self.home / path, "--version"], text=True).split()[1]

    def test_terminal(self):
        before = set(self.files())
        output = self.run_script()
        self.assertEqual(self.version(), "1.0.0")
        self.assertEqual(set(self.files()) - before, {".local/bin/nutriterm"} | {
            f".local/share/doc/nutriterm/{name}" for name in NOTICES})
        self.assertEqual((self.home / ".local/bin/nutriterm").stat().st_mode & 0o777, 0o755)
        self.assertIn("~/.bashrc", output)
        self.assertIn("Start it with  nutriterm", self.run_script(
            PATH=f"{self.home}/.local/bin:/usr/bin:/bin"))

    def test_same_release_downloads_nothing_again(self):
        self.run_script()
        before = self.files()
        self.server.asked.clear()
        self.assertIn("already installed", self.run_script())
        self.assertEqual(self.server.asked, ["/latest/download/SHA256SUMS", "/download/v1.0.0/SHA256SUMS"])
        self.assertEqual(self.files(), before)

    def test_updates_and_never_goes_back(self):
        self.run_script()
        self.release("1.0.1")
        self.run_script()
        self.assertEqual(self.version(), "1.0.1")
        self.release("1.0.0")
        self.assertIn("already installed", self.run_script())
        self.assertEqual(self.version(), "1.0.1")

    def test_keeps_the_program_that_opens_an_old_diary(self):
        old = self.home / ".local/bin/nutriterm"
        old.parent.mkdir(parents=True)
        old.write_text(program("nutriterm", "0.6.1")[1:])
        old.chmod(0o755)
        output = self.run_script()
        self.assertEqual(self.version(), "1.0.0")
        self.assertEqual(self.version(".local/bin/nutriterm-0.6.1"), "0.6.1")
        self.assertIn("nutriterm-0.6.1 backup", output)

    def test_names_another_copy_that_comes_first(self):
        self.stub("nutriterm", "echo nutriterm 0.6.1\n")
        self.assertIn(f"Another copy in {self.stubs}/nutriterm comes first", self.run_script())

    def test_a_bad_download_changes_nothing(self):
        self.run_script()
        self.run_script("--server")
        before = self.files()
        name = f"nutriterm-1.0.1-{LINUX}.tar.gz"
        kit = f"nutriterm-server-1.0.1-{LINUX}.tar.gz"

        def damaged(files):
            for file in (name, kit):
                (files / file).write_bytes((files / file).read_bytes() + b"\n")

        def missing(files):
            (files / name).unlink()
            (files / kit).unlink()

        def unlisted(files):
            (files / "SHA256SUMS").write_text("<html>Not found</html>\n")

        def twice(files):
            listed = (files / "SHA256SUMS").read_text()
            (files / "SHA256SUMS").write_text(listed + listed)

        def empty(files):
            (files / "SHA256SUMS").write_text("")

        for edit, message in ((damaged, "checksum"), (missing, "download failed"), (unlisted, "doesn't list one"),
                              (twice, "doesn't list one"), (empty, "doesn't list one")):
            for part in ("--terminal", "--server"):
                with self.subTest(edit.__name__, part=part):
                    self.release("1.0.1", edit)
                    self.assertIn(message, self.run_script(part, ok=False))
                    self.assertEqual(self.files(), before)

    def test_a_cut_download_changes_nothing(self):
        name = f"nutriterm-1.0.0-{LINUX}.tar.gz"
        for cut in (name, "SHA256SUMS"):
            with self.subTest(cut):
                self.release("1.0.0").cut = {cut}
                before = self.files()
                self.assertIn("download failed", self.run_script(ok=False))
                self.assertEqual(self.files(), before)

    def test_refuses_an_unencrypted_redirect(self):
        self.server.plain = True
        self.assertIn("download failed", self.run_script(ok=False))
        self.assertEqual(self.server.asked, ["/latest/download/SHA256SUMS"])

    def test_works_with_wget(self):
        # The script needs little else, so give it a PATH without curl.
        for tool in ("awk", "cat", "chmod", "cp", "cut", "getconf", "gzip", "id", "mkdir", "mktemp", "mv", "rm",
                     "sha256sum", "sh", "tar", "uname", "wget"):
            found = shutil.which(tool)
            if not found:
                self.skipTest(f"{tool} isn't installed")
            (self.stubs / tool).symlink_to(found)
        if b"Wget2" in subprocess.run(["wget", "--version"], capture_output=True).stdout:
            self.skipTest("Wget2 can't be pointed at the stand-in. It works with the real page.")
        settings = self.root / "wgetrc"
        settings.write_text(f"ca_certificate = {self.root}/ca.pem\n")
        self.shell = shutil.which(self.shell)
        self.run_script(PATH=str(self.stubs), WGETRC=str(settings))
        self.assertEqual(self.version(), "1.0.0")

    def test_a_program_that_cannot_start_is_not_installed(self):
        def broken(files):
            archive(files / f"nutriterm-1.0.1-{LINUX}.tar.gz", {"nutriterm": "!#!/bin/sh\nexit 1\n", **NOTICES})
            checksums(files)
        self.run_script()
        before = self.files()
        self.release("1.0.1", broken)
        self.assertIn("doesn't start", self.run_script(ok=False))
        self.assertEqual(self.files(), before)

    def test_leaves_a_managed_copy_alone(self):
        bin = self.home / ".local/bin"
        bin.mkdir(parents=True)
        (self.home / "elsewhere").write_text("managed")
        (bin / "nutriterm").symlink_to(self.home / "elsewhere")
        self.assertIn("something else may manage it", self.run_script(ok=False))
        self.assertEqual((self.home / "elsewhere").read_text(), "managed")
        self.assertTrue((bin / "nutriterm").is_symlink())

    def test_a_cut_script_does_nothing(self):
        script = SCRIPT.read_bytes()
        whole = script.rstrip()
        before = self.files()
        for end in (*range(0, len(whole), 97), len(whole) - 1):
            result = subprocess.run([self.shell, "-s"], input=script[:end], capture_output=True, cwd=self.home,
                                    env={"HOME": str(self.home), "PATH": "/usr/bin:/bin",
                                         **reach(self.server, self.root / "ca.pem")})
            self.assertEqual(result.stdout, b"", end)
        self.assertEqual((self.server.asked, self.files()), ([], before))
        self.assertFalse((self.home / ".local/bin").exists())

    def test_unsupported_computers(self):
        for system, machine, libc, args, message in (
                ("Linux", "aarch64", "glibc 2.39", [], "no ready-made terminal app for Linux aarch64"),
                ("Linux", "aarch64", "glibc 2.39", ["--server"], "Use --docker"),
                ("Darwin", "x86_64", "", ["--desktop"], "no ready-made desktop app for Darwin x86_64"),
                ("Linux", "x86_64", "glibc 2.31", [], "glibc 2.34 or newer"),
                ("Linux", "x86_64", "", ["--server"], "glibc 2.34 or newer")):
            with self.subTest(system=system, machine=machine, libc=libc, args=args):
                self.stub("uname", f'[ "$1" = -s ] && echo {system} || echo {machine}\n')
                self.stub("getconf", f'[ -n "{libc}" ] && echo "{libc}"\n')
                self.assertIn(message, self.run_script(*args, ok=False))
                self.assertEqual(self.server.asked, [])
        self.assertIn("without sudo", self.sudo())

    def sudo(self):
        self.stub("id", "echo 0\n")
        return self.run_script(ok=False, SUDO_USER="me")

    def test_unknown_option(self):
        self.assertIn("--desktop", self.run_script("--destkop", ok=False))
        self.assertFalse((self.home / ".local/bin").exists())

    @unittest.skipIf(Path("/usr/bin/nutriterm-desktop").exists(), "The package is installed here")
    def test_desktop(self):
        self.stub("zenity", "")
        self.run_script("--desktop")
        self.assertEqual(self.version(".local/bin/nutriterm-desktop"), "1.0.0")
        share = self.home / ".local/share"
        self.assertEqual((share / "applications/nutriterm-desktop.desktop").read_text(),
                         f'[Desktop Entry]\nExec="{self.home}/.local/bin/nutriterm-desktop"\nIcon=nutriterm-desktop\n')
        self.assertTrue((share / "icons/hicolor/256x256/apps/nutriterm-desktop.png").is_file())
        self.assertEqual({file.name for file in (share / "doc/nutriterm-desktop").iterdir()}, set(NOTICES))
        self.release("1.0.1")
        self.run_script("--desktop", "--terminal")
        self.assertEqual((self.version(), self.version(".local/bin/nutriterm-desktop")), ("1.0.1", "1.0.1"))

    @unittest.skipIf(Path("/usr/bin/nutriterm-desktop").exists() or Path("/usr/bin/zenity").exists(), "Installed here")
    def test_desktop_names_what_it_needs(self):
        self.assertIn("WebKitGTK 4.1 and Zenity", self.run_script("--desktop", ok=False))
        self.assertFalse((self.home / ".local/bin/nutriterm-desktop").exists())

    def test_server(self):
        kit, data = self.home / "nutriterm-server", self.home / "NutritermServer/diary"
        self.run_script("--server")
        self.assertEqual(self.version("nutriterm-server/nutriterm-web"), "1.0.0")
        self.assertIn("already installed", self.run_script("--server"))
        data.mkdir(parents=True)
        (data / "diary.sqlite3").write_text("web diary")

        self.release("1.0.1")
        (self.home / "full").touch()
        self.assertIn("backup failed", self.run_script("--server", ok=False))
        self.assertEqual(self.version("nutriterm-server/nutriterm-web"), "1.0.0")
        (self.home / "full").unlink()

        shutil.copy("/usr/bin/sleep", kit / "nutriterm-sync")
        running = subprocess.Popen([kit / "nutriterm-sync", "60"])
        try:
            self.assertIn("Nutriterm is running", self.run_script("--server", ok=False))
        finally:
            running.kill()
            running.wait()
        self.assertFalse((self.home / "backup.tar.gz").exists())

        self.run_script("--server")
        self.assertEqual(self.version("nutriterm-server/nutriterm-web"), "1.0.1")
        self.assertEqual(self.version(".nutriterm-server.previous/nutriterm-web"), "1.0.0")
        self.assertEqual((self.home / "backup.tar.gz").read_text(), "saved\n")
        self.assertEqual((data / "diary.sqlite3").read_text(), "web diary")

    def test_leaves_an_unrelated_folder_alone(self):
        for name in ("nutriterm-server", ".nutriterm-server.previous"):
            with self.subTest(name):
                (self.home / name).mkdir()
                (self.home / name / "notes").write_text("mine")
                self.assertIn("isn't a Nutriterm server", self.run_script("--server", ok=False))
                self.assertEqual((self.home / name / "notes").read_text(), "mine")
                shutil.rmtree(self.home / name)

    def test_docker(self):
        log = self.home / "docker.log"
        # One file for each container, named after the folder that made it.
        made = self.home / "containers"
        made.mkdir()
        self.stub("docker", """
case "$1 $2" in
    "ps -aq")
        for made in "$HOME"/containers/*; do
            [ -e "$made" ] || continue
            case "$*" in
                *working_dir=*) case "$*" in *"working_dir=$HOME/${made##*/}") cat "$made" ;; esac ;;
                *) cat "$made" ;;
            esac
        done
        exit ;;
    "compose exec") cat "$HOME/paired" 2> /dev/null; exit ;;
    "compose port") [ ! -e "$HOME/no-port" ]; exit ;;
esac
echo "docker $*" >> "$DOCKER_LOG"
[ "$1 $2 $3" != "compose up -d" ] || {
    echo 1234 > "$HOME/containers/${PWD##*/}"
    [ ! -e "$HOME/port-taken" ] || { touch "$HOME/no-port"; echo "port is already allocated" >&2; exit 1; }
    [ "$4" = --no-recreate ] || rm -f "$HOME/no-port"
}
""")

        def ran(ok=True):
            log.write_text("")
            output = self.run_script("--docker", ok=ok, DOCKER_LOG=str(log))
            return output, log.read_text().splitlines()[2:]

        up, keys = "docker compose up -d --no-recreate", ["transfer browser-key", "transfer pair webhost"]
        # Another program has the port. Docker has made the containers by then.
        (self.home / "port-taken").touch()
        output, steps = ran(ok=False)
        self.assertEqual(steps, [up])
        self.assertIn("already allocated", output)
        self.assertNotIn("set up", output)
        # With the port free, the same command opens it, finishes and shows where the keys are.
        (self.home / "port-taken").unlink()
        output, steps = ran()
        self.assertEqual(steps, [up, "docker compose up -d", *keys])
        self.assertIn("choose browser.key", output)
        # Once more changes nothing.
        (self.home / "paired").write_text("phone\nwebhost\n")
        output, steps = ran()
        self.assertEqual(steps, [up])
        self.assertIn("is set up and running", output)
        self.assertIn("browser.key", output)
        # A newer version upgrades, and tries again if that failed before the swap.
        self.release("1.0.1")
        for _ in range(2):
            self.assertEqual(ran()[1], ["transfer upgrade"])
        self.assertTrue((self.home / "nutriterm-docker-1.0.0").is_dir())
        # After it, both folders exist and the containers are the new one's.
        (made / "nutriterm-docker-1.0.0").rename(made / "nutriterm-docker-1.0.1")
        output, steps = ran()
        self.assertEqual(steps, [up])
        self.assertIn("Nutriterm 1.0.1 is set up", output)


@unittest.skipUnless(shutil.which("bash"), "Bash isn't installed")
class InstallWithBash(Install):
    shell = "bash"


def serve(folder, env):
    """Serve real files and print what was asked for. ENV gets the settings that send curl here."""
    listed = (Path(folder) / "SHA256SUMS").read_text().split()
    version = next(name.split("-")[1] for name in listed if name.endswith(f"-{LINUX}.tar.gz") and "server" not in name)
    with tempfile.TemporaryDirectory() as tmp:
        with serving(Release(Path(folder), version, certificate(Path(tmp)))) as server:
            server.shown = True
            ready = Path(env + ".part")
            ready.write_text("".join(f"{k}={v}\n" for k, v in reach(server, Path(tmp, "ca.pem")).items()))
            ready.rename(env)
            threading.Event().wait()


if __name__ == "__main__":
    if sys.argv[1:2] == ["serve"]:
        serve(*sys.argv[2:])
    else:
        unittest.main()
