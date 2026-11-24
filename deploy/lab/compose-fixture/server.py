import json
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path not in {"/", "/health"}:
            self.send_error(404)
            return
        payload = json.dumps(
            {
                "service": "compose-web",
                "healthy": True,
                "runtime_secret_configured": bool(os.environ.get("ACCEPTANCE_TOKEN")),
            }
        ).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, format, *args):
        print(f"web request: {format % args}", flush=True)


print(f"compose web ready on :8080 token={os.environ.get('ACCEPTANCE_TOKEN', '')}", flush=True)
ThreadingHTTPServer(("0.0.0.0", 8080), Handler).serve_forever()
