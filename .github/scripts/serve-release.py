#!/usr/bin/env python3
"""Serves a folder as the release pages `allot update` reads, on loopback, for the update tests.

    serve-release.py <folder> <port> <latest tag>

The folder holds download/<tag>/<file>. `GET /releases/latest` answers a redirect to
/releases/tag/<latest tag>, as github.com does, and every other path under /releases/ is a
file of the folder, so ALLOT_UPDATE_BASE=http://127.0.0.1:<port>/releases reaches it.

A test that publishes a newer release while the server runs writes its tag into the folder's
`latest.tag`; the file, when it exists, wins over the argument.

`GET /releases` lists every release of the folder the way GitHub's API does, for checks that count
pre-releases: each download/<tag>, so download/v1.2.3-beta.1 is a published beta.
"""

import functools
import http.server
import io
import json
import pathlib
import sys

PREFIX = "/releases"


class Handler(http.server.SimpleHTTPRequestHandler):
    latest = ""

    def latest_tag(self):
        try:
            tag = (pathlib.Path(self.directory) / "latest.tag").read_text().strip()
        except OSError:
            return self.latest
        return tag or self.latest

    def send_list(self):
        tags = {self.latest_tag()}
        download = pathlib.Path(self.directory) / "download"
        if download.is_dir():
            tags.update(entry.name for entry in download.iterdir() if entry.is_dir())
        listed = [
            {"tag_name": tag, "draft": False, "prerelease": "-" in tag} for tag in sorted(tags)
        ]
        body = json.dumps(listed).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        return io.BytesIO(body)

    def send_head(self):
        if self.path.partition("?")[0] == PREFIX:
            return self.send_list()
        if self.path == f"{PREFIX}/latest":
            self.send_response(302)
            self.send_header("Location", f"{PREFIX}/tag/{self.latest_tag()}")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return None
        if not self.path.startswith(f"{PREFIX}/"):
            self.send_error(404)
            return None
        self.path = self.path[len(PREFIX) :]
        return super().send_head()


def main():
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    folder, port, latest = sys.argv[1], int(sys.argv[2]), sys.argv[3]
    Handler.latest = latest
    handler = functools.partial(Handler, directory=folder)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), handler)
    server.serve_forever()


if __name__ == "__main__":
    main()
