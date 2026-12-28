#!/usr/bin/env python3
"""Stand in for GitHub on this computer, to try a whole update before publishing.

Build both versions with --rehearsal, NUTRITERM_UPDATE_REHEARSAL set to this
address and a throwaway signing key. Only this computer can reach the server.
"""

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path


class Releases(BaseHTTPRequestHandler):
    def do_GET(self):
        folder, version = self.server.folder, self.server.version
        files = {f"/v{version}/{path.name}": path for path in folder.iterdir() if path.is_file()}
        if self.path == "/latest":
            body = json.dumps({"tag_name": f"v{version}", "draft": False, "prerelease": False}).encode()
        elif self.path in files:
            body = files[self.path].read_bytes()
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("version", help="version to offer, such as 1.0.1")
    parser.add_argument("folder", type=Path, help="signed packages and their .update.json files")
    parser.add_argument("--port", type=int, default=8099)
    args = parser.parse_args()
    server = ThreadingHTTPServer(("127.0.0.1", args.port), Releases)
    server.folder, server.version = args.folder, args.version
    print(f"Offering {args.version} at http://127.0.0.1:{args.port}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
