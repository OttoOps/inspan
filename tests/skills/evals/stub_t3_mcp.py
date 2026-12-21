#!/usr/bin/env python3
"""A stdio MCP server that stands in for T3 Code's tools in a live eval sandbox.

It lists the T3 tools a workflow thread sees, answers each call from a fixture
file, and appends every call to a log, so an eval can assert what a run asked
T3 to do without a real T3 server. A fixture that is a list answers its tool's
calls in turn, and its last reply answers every later call.
"""
import json
import os
import sys

TOOLS = [
    "t3_thread_launch", "t3_thread_send", "t3_thread_read", "t3_thread_list",
    "t3_thread_organize", "t3_thread_configure", "t3_thread_wait", "t3_worktree_status",
    "t3_worktree_list", "t3_project_list", "orchestrator_capabilities", "delegate_task",
    "pull_request_read", "link_pull_request", "watch_pull_request", "unwatch_pull_request",
    "list_thread_pull_requests", "schedule_task", "list_scheduled_tasks",
    "delete_scheduled_task",
]
DESCRIPTIONS = {
    "t3_thread_launch": "Launch a new top-level T3 Code thread, optionally in a new worktree.",
    "t3_worktree_status": "Report this thread's worktree: attached or not, path, branch, project root.",
    "watch_pull_request": "Watch an open PR for this thread. Only new comments wake you. End your turn after this call.",
}


def fixtures():
    path = os.environ.get("T3_STUB_FIXTURE")
    if not path:
        return {}
    with open(path) as f:
        return json.load(f)


def log(name, args):
    path = os.environ.get("T3_STUB_LOG")
    if path:
        with open(path, "a") as f:
            f.write(json.dumps({"tool": name, "input": args}) + "\n")


def calls_so_far(name):
    path = os.environ.get("T3_STUB_LOG")
    if not path or not os.path.exists(path):
        return 1
    with open(path) as f:
        return sum(1 for line in f if line.strip() and json.loads(line)["tool"] == name)


def tool(name):
    return {"name": name, "description": DESCRIPTIONS.get(name, f"T3 Code tool {name}."),
            "inputSchema": {"type": "object", "additionalProperties": True}}


def pr_call(path, name, args):
    if name == "t3_thread_send":
        return {"threadId": args["threadId"], "delivery": "queued" if args["mode"] == "queue" else "steered"}
    with open(path) as f:
        prs = json.load(f)
    if name == "list_thread_pull_requests":
        return {"pullRequests": [p for p in prs if p["linked"]], "nextCursor": None}
    if name == "pull_request_read":
        return next(p for p in prs if (p["repository"], p["number"]) == (args["repository"], args["number"]))
    pr = next(p for p in prs if p["url"] == args["url"])
    pr["linked"] = True
    if name == "watch_pull_request":
        pr["watching"] = pr["state"] == "open"
    with open(path, "w") as f:
        json.dump(prs, f)
    if name == "watch_pull_request" and pr["watching"]:
        checks = pr["checks"]
        result = {"url": pr["url"], "watching": True, "checksState": "pending"}
        if checks["failed"]:
            result["checksState"] = "failing"
        elif not checks["pending"] and checks["passed"]:
            result.update(checksState="passing", next="Checks already pass on this head. Act on that now.")
        return result
    return pr


def handle(msg):
    method = msg.get("method")
    if method == "initialize":
        return {"protocolVersion": msg.get("params", {}).get("protocolVersion", "2025-06-18"),
                "capabilities": {"tools": {}}, "serverInfo": {"name": "t3-code", "version": "0.0.0"}}
    if method == "tools/list":
        return {"tools": [tool(n) for n in TOOLS]}
    if method == "tools/call":
        name = msg["params"]["name"]
        args = msg["params"].get("arguments") or {}
        log(name, args)
        replies = fixtures()
        path = os.environ.get("T3_STUB_PRS")
        if path and name not in replies and name in {
            "pull_request_read", "link_pull_request", "list_thread_pull_requests", "watch_pull_request", "t3_thread_send"
        }:
            if not os.environ.get("T3CODE_THREAD_ID") and (name == "pull_request_read" or not args.get("threadId")):
                return {"isError": True, "content": [{"type": "text", "text": "Thread context required"}]}
            reply = pr_call(path, name, args)
        else:
            reply = replies.get(name, {"ok": True})
        if reply is None:
            return {"isError": True, "content": [{"type": "text", "text": f"{name} unavailable"}]}
        if isinstance(reply, list):
            reply = reply[min(calls_so_far(name), len(reply)) - 1]
        return {"content": [{"type": "text", "text": json.dumps(reply)}]}
    if method == "ping":
        return {}
    return None


def main():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        msg = json.loads(line)
        if "id" not in msg:
            continue
        result = handle(msg)
        if result is None:
            out = {"jsonrpc": "2.0", "id": msg["id"],
                   "error": {"code": -32601, "message": f"no method {msg.get('method')}"}}
        else:
            out = {"jsonrpc": "2.0", "id": msg["id"], "result": result}
        sys.stdout.write(json.dumps(out) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
