"""Prepare an opt-in live handoff trial and exercise its local policy without dispatch."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


WORK = "delegist-live-handoff"


def write_json(path, data):
    path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


def agent(contextist, database, policy, operation, error=None):
    result = subprocess.run(
        [contextist, "agent", database, policy],
        input=json.dumps({"protocol": 1, "operation": operation}),
        capture_output=True, text=True, timeout=15,
    )
    reply = json.loads(result.stdout)
    if reply.get("protocol") != 1 or result.returncode != (1 if error else 0):
        raise RuntimeError(f"unexpected Contextist response to {operation['op']}")
    if error:
        if reply.get("ok") is not False or reply.get("error", {}).get("code") != error:
            raise RuntimeError(f"expected {error} from {operation['op']}")
        return None
    if reply.get("ok") is not True:
        raise RuntimeError(f"expected success from {operation['op']}")
    return reply["result"]


def prepare(contextist, delegist, root):
    first = root / "agent-a.json"
    replacement = root / "agent-b.json"
    database = root / "live.db"
    write_json(first, {"principal": "trial-a", "work": {WORK: ["read", "initialize", "plan", "update"]}})
    write_json(replacement, {"principal": "trial-b", "work": {WORK: ["read", "update"]}})
    list_work = {"op": "list_work"}
    initialize = {"op": "initialize", "work": WORK, "title": "Local preflight only", "command_id": "probe-init"}

    with tempfile.TemporaryDirectory(prefix="policy-probe-", dir=root) as probe:
        probe_db = Path(probe) / "probe.db"
        agent(contextist, probe_db, replacement, initialize, error="forbidden")
        started = agent(contextist, probe_db, first, initialize)["head"]
        discovered = agent(contextist, probe_db, replacement, list_work)["works"]
        if [entry["work"] for entry in discovered] != [WORK]:
            raise RuntimeError("replacement did not discover the scoped work")
        agent(contextist, probe_db, replacement, {"op": "read", "work": "other-work"}, error="forbidden")
        commit = {"op": "commit", "work": WORK, "expected": started, "command_id": "probe-commit"}
        agent(contextist, probe_db, replacement, {
            **commit, "change": {"type": "activate", "preparation": 1},
        }, error="forbidden")
        request = {
            **commit, "change": {
                "type": "save_checkpoint", "id": "probe", "next_step": "Await host verification.",
            },
        }
        updated = agent(contextist, probe_db, replacement, request)
        if updated["head"]["revision"] != started["revision"] + 1:
            raise RuntimeError("replacement checkpoint did not advance the head")
        if agent(contextist, probe_db, replacement, request) != updated:
            raise RuntimeError("exact retry did not return the original checkpoint commit")

    if agent(contextist, database, first, list_work)["works"]:
        raise RuntimeError("live database must start with no initialized work")
    doctor = subprocess.run(
        [delegist, "doctor"], capture_output=True, text=True, timeout=30,
    )
    report = {
        "work": WORK,
        "live_database_empty": True,
        "local_policy_probe": "passed",
        "delegist_doctor_exit": doctor.returncode,
        "delegist_doctor": json.loads(doctor.stdout),
        "delegist_run_invocations": 0,
        "live_handoff": "not_attempted",
    }
    write_json(root / "preflight.json", report)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("contextist", type=Path)
    parser.add_argument("delegist", type=Path)
    args = parser.parse_args()
    os.umask(0o077)
    root = Path(tempfile.mkdtemp(prefix="contextist-grokbot-handoff-"))
    report = prepare(args.contextist.resolve(), args.delegist.resolve(), root)
    print(json.dumps({"run_directory": str(root), **report}, indent=2))
