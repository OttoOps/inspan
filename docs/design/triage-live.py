#!/usr/bin/env python3
"""Optional zero-dependency local live bridge for docs/design/triage-dashboard.html.

Combines authenticated GitHub GraphQL (blocked-by links, sub-issues, review
decisions, merge queue, status checks) via `gh` with live local inspan board state
from http://127.0.0.1:47731/api/state.

Run:
    python3 docs/design/triage-live.py
Then open:
    http://127.0.0.1:47739/
"""

from __future__ import annotations

import json
import os
import subprocess
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

OWNER = os.environ.get("INSPAN_REPO_OWNER", "OttoOps")
REPO = os.environ.get("INSPAN_REPO_NAME", "inspan")
HOST = os.environ.get("INSPAN_DASH_HOST", "127.0.0.1")
PORT = int(os.environ.get("INSPAN_DASH_PORT", "47739"))
BOARD_URL = os.environ.get("INSPAN_BOARD_URL", "http://127.0.0.1:47731/api/state")
HTML_PATH = Path(__file__).resolve().parent / "triage-dashboard.html"
CACHE_TTL_SECS = 15.0

GRAPHQL_QUERY = f"""
{{
  repository(owner: "{OWNER}", name: "{REPO}") {{
    issues(first: 80, orderBy: {{field: UPDATED_AT, direction: DESC}}) {{
      nodes {{
        number
        title
        state
        body
        updatedAt
        milestone {{ title }}
        labels(first: 10) {{ nodes {{ name }} }}
        blockedBy(first: 10) {{ nodes {{ number state }} }}
        parent {{ number }}
      }}
    }}
    pullRequests(states: OPEN, first: 30) {{
      nodes {{
        number
        title
        body
        url
        headRefName
        reviewDecision
        isInMergeQueue
        commits(last: 1) {{
          nodes {{
            commit {{
              statusCheckRollup {{ state }}
            }}
          }}
        }}
      }}
    }}
  }}
}}
"""

_cache: dict[str, Any] = {"at": 0.0, "payload": None}


def fetch_github() -> tuple[list[dict[str, Any]], list[dict[str, Any]], list[dict[str, int]]]:
    proc = subprocess.run(
        [
            "gh",
            "api",
            "graphql",
            "-H",
            "GraphQL-Features: issue_dependencies",
            "-f",
            f"query={GRAPHQL_QUERY}",
        ],
        capture_output=True,
        text=True,
        timeout=15,
        check=True,
    )
    raw = json.loads(proc.stdout)
    repo = raw["data"]["repository"]

    edges: list[dict[str, int]] = []
    issues: list[dict[str, Any]] = []
    for n in repo["issues"]["nodes"]:
        for b in (n.get("blockedBy") or {}).get("nodes") or []:
            edges.append({"from": b["number"], "to": n["number"]})
        issues.append(
            {
                "number": n["number"],
                "title": n["title"],
                "state": n["state"],
                "body": n.get("body") or "",
                "updatedAt": n.get("updatedAt"),
                "milestone": n.get("milestone"),
                "labels": [l["name"] for l in (n.get("labels") or {}).get("nodes") or []],
                "parent": (n.get("parent") or {}).get("number"),
            }
        )

    prs: list[dict[str, Any]] = []
    for pr in repo["pullRequests"]["nodes"]:
        commits = (pr.get("commits") or {}).get("nodes") or []
        rollup = "PENDING"
        if commits:
            rollup = ((commits[0].get("commit") or {}).get("statusCheckRollup") or {}).get(
                "state", "PENDING"
            )
        checks = (
            "passing"
            if rollup == "SUCCESS"
            else "failing"
            if rollup in ("FAILURE", "ERROR")
            else "pending"
        )
        review = pr.get("reviewDecision")
        queued = bool(pr.get("isInMergeQueue"))
        parts: list[str] = []
        if queued:
            parts.append("queued")
        elif review == "APPROVED":
            parts.append("approved")
        elif review == "CHANGES_REQUESTED":
            parts.append("changes req.")
        parts.append(f"CI {checks}")
        prs.append(
            {
                "number": pr["number"],
                "title": pr["title"],
                "body": pr.get("body") or "",
                "url": pr["url"],
                "headRefName": pr["headRefName"],
                "checks": checks,
                "review": review,
                "queued": queued,
                "stateLabel": " · ".join(parts),
            }
        )

    return issues, prs, edges


def fetch_board() -> dict[str, Any] | None:
    try:
        req = urllib.request.Request(BOARD_URL, headers={"Accept": "application/json"})
        with urllib.request.urlopen(req, timeout=2.5) as resp:
            return json.loads(resp.read().decode("utf-8"))
    except (urllib.error.URLError, TimeoutError, OSError, json.JSONDecodeError):
        return None


def build_live_payload() -> dict[str, Any]:
    now = time.monotonic()
    if _cache["payload"] is not None and (now - _cache["at"]) < CACHE_TTL_SECS:
        return _cache["payload"]

    issues, prs, edges = fetch_github()
    t3_state = fetch_board()
    payload = {
        "fetchedAt": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "issues": issues,
        "pullRequests": prs,
        "edges": edges,
        "t3State": t3_state,
    }
    _cache["at"] = now
    _cache["payload"] = payload
    return payload


class Handler(BaseHTTPRequestHandler):
    def log_message(self, format: str, *args: Any) -> None:
        return

    def _send(self, code: int, content_type: str, body: bytes) -> None:
        self.send_response(code)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Access-Control-Allow-Origin", "*")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self) -> None:
        if self.path in ("/", "/index.html", "/triage-dashboard.html"):
            self._send(200, "text/html; charset=utf-8", HTML_PATH.read_bytes())
        elif self.path.startswith("/api/live"):
            try:
                body = json.dumps(build_live_payload()).encode("utf-8")
                self._send(200, "application/json; charset=utf-8", body)
            except Exception as exc:
                err = json.dumps({"error": str(exc)}).encode("utf-8")
                self._send(502, "application/json; charset=utf-8", err)
        else:
            self._send(404, "text/plain; charset=utf-8", b"Not found")


def main() -> None:
    server = ThreadingHTTPServer((HOST, PORT), Handler)
    print(f"Live triage dashboard: http://{HOST}:{PORT}/")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
