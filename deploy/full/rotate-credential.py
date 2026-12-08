#!/usr/bin/env python3
"""Review and finish rotation of the native k3s credential through local DEEPLOi."""

import argparse
import getpass
import http.cookiejar
import json
from pathlib import Path
import urllib.error
import urllib.request
from uuid import UUID


class NoRedirects(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, request, file_pointer, code, message, headers, url):
        return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cluster", type=UUID, help="Native managed cluster ID when more than one exists.")
    parser.add_argument("--owner", required=True)
    parser.add_argument("--password-file", type=Path, help="Read the owner password from a private file.")
    parser.add_argument("--confirm", help="Exact confirmation printed by review.")
    args = parser.parse_args()
    client = urllib.request.build_opener(
        urllib.request.ProxyHandler({}),
        NoRedirects(),
        urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()),
    )

    def request(path, payload=None, csrf=None):
        headers = {"Accept": "application/json"}
        data = None
        if payload is not None:
            data = json.dumps(payload).encode()
            headers["Content-Type"] = "application/json"
        if csrf:
            headers["X-CSRF-Token"] = csrf
        request = urllib.request.Request("http://127.0.0.1:8080/api" + path, data, headers)
        with client.open(request, timeout=180) as response:
            return json.load(response)

    password = (args.password_file.read_text().rstrip("\r\n") if args.password_file
                else getpass.getpass("DEEPLOi owner password: "))
    csrf = request("/auth/login", {"username": args.owner, "password": password})["csrf_token"]
    del password
    cluster = args.cluster
    if cluster is None:
        candidates = [row["id"] for row in request("/clusters")["items"]
                      if row["ownership_class"] == "managed" and row["distribution"] == "k3s"]
        if len(candidates) != 1:
            raise SystemExit("Pass --cluster with the native managed cluster ID.")
        cluster = UUID(candidates[0])
    path = f"/clusters/{cluster}/credential-rotation"
    if args.confirm is None:
        print(json.dumps(request(path), indent=2))
        return
    for _ in range(2):
        result = request(path, {"confirmation": args.confirm}, csrf)
        print(json.dumps(result, indent=2), flush=True)
        if result["phase"] == "completed":
            return
        if result["phase"] != "switched":
            break
    raise SystemExit("Rotation is incomplete. Review its current phase and resume with the same confirmation.")


if __name__ == "__main__":
    try:
        main()
    except urllib.error.HTTPError as error:
        raise SystemExit(f"DEEPLOi returned HTTP {error.code}. Review the rotation state or check the native service logs.") from None
    except (OSError, KeyError, ValueError) as error:
        raise SystemExit(f"Native credential rotation interrupted: {error}") from None
