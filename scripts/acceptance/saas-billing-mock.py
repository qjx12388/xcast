#!/usr/bin/env python3
"""Tiny local Stripe substitute used by the SaaS billing acceptance run."""
from http.server import BaseHTTPRequestHandler, HTTPServer
import json

state = {"checkout": 0, "subscription": {"id": "sub_test", "customer": "cus_test", "status": "active"}}

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass
    def do_POST(self):
        if self.path == "/v1/checkout/sessions":
            state["checkout"] += 1
            self.reply({"id": "cs_test", "url": "http://stripe.test/session/cs_test"})
        elif self.path == "/debug/status":
            length = int(self.headers.get("Content-Length", "0"))
            state["subscription"]["status"] = json.loads(self.rfile.read(length))["status"]
            self.reply(state["subscription"])
        else:
            self.send_error(404)
    def do_GET(self):
        if self.path == "/v1/subscriptions/sub_test":
            self.reply(state["subscription"])
        elif self.path == "/debug":
            self.reply({"checkout": state["checkout"]})
        else:
            self.send_error(404)
    def reply(self, value):
        payload = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

if __name__ == "__main__":
    HTTPServer(("127.0.0.1", 19090), Handler).serve_forever()
