"""A minimal Git smart-HTTP server for tests: serves bare repositories under a
root through `git http-backend`, but only to clients that present the right
token as the Basic-auth password. Every request is logged for the test to
inspect. Prints its port on the first line of standard output."""

import base64
import http.server
import os
import subprocess
import sys

ROOT, TOKEN, BACKEND, LOG = sys.argv[1:5]


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def record(self, outcome, user=""):
        with open(LOG, "a") as log:
            log.write(f"{self.command} {self.path} {outcome} user={user}\n")

    def handle_any(self):
        header = self.headers.get("Authorization", "")
        user, password = "", None
        if header.startswith("Basic "):
            try:
                user, _, password = (
                    base64.b64decode(header[6:]).decode().partition(":")
                )
            except Exception:
                password = None
        length = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(length) if length else b""
        if password != TOKEN:
            self.record("denied" if header else "anonymous", user)
            self.send_response(401)
            self.send_header("WWW-Authenticate", 'Basic realm="devledger-test"')
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        self.record("ok", user)
        path, _, query = self.path.partition("?")
        env = {
            "PATH": os.environ.get("PATH", ""),
            "GIT_PROJECT_ROOT": ROOT,
            "GIT_HTTP_EXPORT_ALL": "1",
            "GIT_CONFIG_GLOBAL": "/dev/null",
            "GIT_CONFIG_NOSYSTEM": "1",
            "REQUEST_METHOD": self.command,
            "PATH_INFO": path,
            "QUERY_STRING": query,
            "CONTENT_TYPE": self.headers.get("Content-Type", ""),
            "CONTENT_LENGTH": str(len(body)),
            "REMOTE_USER": user,
            "REMOTE_ADDR": "127.0.0.1",
        }
        if "Content-Encoding" in self.headers:
            env["HTTP_CONTENT_ENCODING"] = self.headers["Content-Encoding"]
        if "Git-Protocol" in self.headers:
            env["GIT_PROTOCOL"] = self.headers["Git-Protocol"]
        done = subprocess.run([BACKEND], input=body, env=env, capture_output=True)
        head, _, out = done.stdout.partition(b"\r\n\r\n")
        status, headers = 200, []
        for line in head.split(b"\r\n"):
            key, _, value = line.partition(b": ")
            if key.lower() == b"status":
                status = int(value.split()[0])
            elif key:
                headers.append((key.decode(), value.decode()))
        self.send_response(status)
        for key, value in headers:
            self.send_header(key, value)
        self.send_header("Content-Length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)

    do_GET = handle_any
    do_POST = handle_any


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
print(server.server_port, flush=True)
server.serve_forever()
