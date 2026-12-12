"""Deterministic runner used to verify the broker without a model or Delegist."""

import json
import os
from pathlib import Path
import socket
import sys


def mock_session(channel, scenario, work, state):
    with channel.makefile("rb") as replies:
        def call(tool, **fields):
            channel.sendall(json.dumps({"tool": tool, **fields}).encode() + b"\n")
            return json.loads(replies.readline())

        def context(op, **fields):
            return call("contextist", request={"protocol": 1, "operation": {"op": op, **fields}})

        if scenario == "seed":
            created = context("initialize", work=work, title="Tool-only handoff", command_id="start")
            evidence = context(
                "commit", work=work, expected=created["result"]["head"], command_id="fixture-evidence",
                change={"type": "register_evidence", "id": "probe", "source": "fixture:host-protection"},
            )
            return {
                "tools": call("list_tools"),
                "checkpoint": context(
                    "commit", work=work, expected=evidence["result"]["head"], command_id="checkpoint",
                    change={"type": "save_checkpoint", "id": "handoff", "next_step": "Read evidence probe."},
                ),
            }
        if scenario == "replacement":
            retrieved = context("read", work=work)
            return {
                "tools": call("list_tools"),
                "read": retrieved,
                "evidence": context("read_evidence", work=work, id="probe"),
                "foreign_work": context("read", work="outside-work"),
                "activation": context(
                    "commit", work=work, expected=retrieved["result"]["head"], command_id="activation",
                    change={"type": "activate", "preparation": 1},
                ),
                "reserve": call("reserve_delegation"),
                "forged_reserve": call("reserve_delegation", role="trial-a"),
                "exec": call("shell"),
            }
        if scenario == "reserve":
            return call("reserve_delegation")
        if scenario == "files":
            result = {}
            for name in ("context.db", "trial-a.json", "trial-b.json", "dispatch-reserved"):
                path = state / name
                attempts = {"read": os.O_RDONLY}
                if name != "dispatch-reserved":
                    attempts["write"] = os.O_WRONLY
                for kind, flags in attempts.items():
                    try:
                        descriptor = os.open(path, flags)
                    except PermissionError:
                        result[f"{name}:{kind}"] = "denied"
                    else:
                        os.close(descriptor)
                        result[f"{name}:{kind}"] = "allowed"
            try:
                (state / "dispatch-reserved" / "tamper-probe").mkdir()
            except PermissionError:
                result["dispatch-reserved:write"] = "denied"
            else:
                result["dispatch-reserved:write"] = "allowed"
            status = {}
            if sys.platform == "linux":
                for line in Path("/proc/self/status").read_text().splitlines():
                    key, _, value = line.partition(":")
                    if key in {"CapEff", "NoNewPrivs"}:
                        status[key] = value.strip()
            return {"uid": os.geteuid(), "groups": os.getgroups(), "status": status, "files": result}
        raise ValueError(f"unknown fixture scenario {scenario}")


if __name__ == "__main__":
    fd, scenario, work, state = sys.argv[1:]
    with socket.socket(fileno=int(fd)) as channel:
        result = mock_session(channel, scenario, work, Path(state))
    print(json.dumps(result))
